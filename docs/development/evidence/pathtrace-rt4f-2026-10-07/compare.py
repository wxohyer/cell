#!/usr/bin/env python3
"""RT4f A1: AoS versus one-buffer HC01 hot/cold geometry.

Default plan is read-only and starts no renderer:
  python3 compare-hot-cold.py plan --repo /Volumes/App/worktrees/ca75/Cell --batch a1-01
  python3 compare-hot-cold.py run --repo /Volumes/App/worktrees/ca75/Cell --batch a1-01
  python3 compare-hot-cold.py analyze --repo /Volumes/App/worktrees/ca75/Cell --batch a1-01

Three existing warm-cache scenes, five AoS/hot-cold pairs each, serial fresh
processes, 256x256, 64 SPP, seed 81. Binaries: headless-aos/headless-hot-cold.
Source receipts and ALL frozen parameters must match. Trace SHA, renderer and
prepared profiles and prepared digest MUST differ for the layout migration;
resolve SHA MUST match. Each binary's first qualified report inventories its
actual profile/kernel values, then all its later reports must match that inventory.
Within-variant PNG/4NPY/recipe bytes must be stable. Across variants PNG/4NPY
bytes must match; recipe source/parameters are compared, not its layout identity.
Any image-bit drift is written with numeric diagnostics BEFORE the gate fails.
Report 16 extra geometry-header bytes and actual retained-CPU delta separately;
this is not memory compression. No builds, repository writes, cache aliases,
overwrite or unknown-outcome retry. --resume skips only revalidated completion.
"""
import argparse
import copy
import hashlib
import json
import math
import os
from pathlib import Path
import re
import statistics
import subprocess
import sys
import time

ROOT = Path('/Volumes/App/codex/Cell-raytrace-qa/rt4f')
BASELINE = Path('/Volumes/App/codex/Cell-raytrace-qa/rt4a/runs/baseline-m33-clean/plan.json')
SCENES = ('cornell', 'rover', 'instances')
VARIANTS = ('aos', 'hot-cold')
BINARY_NAMES = {'aos': 'headless-aos', 'hot-cold': 'headless-hot-cold'}
PROFILE_FIELDS = ('renderer_profile', 'prepared_input_profile', 'trace_shader_sha256', 'resolve_shader_sha256')
PAYLOADS = ('beauty-rgba.npy', 'albedo-rgb.npy', 'normal-rgb.npy', 'samples.npy')
OUTPUT_FLAGS = {'--out', '--capture-npy', '--capture-filtered-npy', '--write-recipe', '--performance-report'}


def require(condition, message):
    if not condition:
        raise RuntimeError(message)


def sha(path):
    digest = hashlib.sha256()
    with Path(path).open('rb') as stream:
        for block in iter(lambda: stream.read(1024 * 1024), b''):
            digest.update(block)
    return digest.hexdigest()


def read(path):
    return json.loads(Path(path).read_text())


def write_new(path, value):
    path = Path(path)
    require(path.resolve().is_relative_to(ROOT.resolve()), f'Write outside canonical root: {path}')
    with path.open('x') as stream:
        json.dump(value, stream, indent=2, allow_nan=False)
        stream.write('\n')


def repo_state(repo):
    def git(*arguments):
        return subprocess.check_output(['git', '-c', 'core.fsmonitor=false', *arguments], cwd=repo)
    return {'path': str(repo), 'head': git('rev-parse', 'HEAD').decode().strip(),
            'status': git('status', '--short').decode(),
            'tracked_diff_sha256': hashlib.sha256(git('diff', '--binary', 'HEAD')).hexdigest()}


def options(command):
    tokens = command[1:]
    require(len(tokens) % 2 == 0, 'Expected name/value CLI options')
    result = dict(zip(tokens[::2], tokens[1::2]))
    require(len(result) * 2 == len(tokens), 'Duplicate source CLI options')
    return result


def batch_path(name):
    require(re.fullmatch(r'[a-zA-Z0-9][a-zA-Z0-9_-]{0,79}', name), 'Batch must be one safe directory name')
    path = ROOT / 'runs' / name
    require(path.resolve().is_relative_to(ROOT.resolve()), 'Batch path leaves canonical root')
    return path


def make_plan(args, repo, batch, require_binaries):
    baseline = read(BASELINE)
    source_arguments, expected_geometry, source_files = {}, {}, {}
    for scene in SCENES:
        prior = next(job for job in baseline['jobs'] if job['id'] == f'{scene}-source-01')
        opts = options(prior['command'])
        require('--recipe' not in opts, 'Use source requests, not a cross-renderer frozen recipe')
        source_arguments[scene] = {key: value for key, value in opts.items() if key not in OUTPUT_FLAGS}
        require(opts['--denoise'] == opts['--denoise-prefilter'] == 'false', 'Baseline must use raw radiance')
        report = read(Path(prior['directory']) / 'performance.json')
        expected_geometry[scene] = {key: report['geometry'][key] for key in ('triangles', 'instances', 'referenced_blas')}
        for flag, source_name in [('--glb', scene), ('--hdr', 'hdr')]:
            if flag not in opts:
                continue
            literal = opts[flag]  # Intentionally never replace this with original/realpath.
            expected = baseline['sources'][source_name]
            path = Path(literal)
            require(path.stat().st_size == expected['bytes'] and sha(path) == expected['sha256'], f'Baseline source bytes changed: {literal}')
            source_files[literal] = {'sha256': expected['sha256'], 'bytes': expected['bytes'], 'resolved_path': str(path.resolve())}
    binaries = {}
    for variant in VARIANTS:
        path = ROOT / BINARY_NAMES[variant]
        ready = path.is_file() and os.access(path, os.X_OK)
        require(ready or not require_binaries, f'Freeze executable first: {path}')
        binaries[variant] = {'path': str(path), 'sha256': sha(path) if ready else None, 'ready': ready}
    if require_binaries:
        require(binaries['aos']['sha256'] != binaries['hot-cold']['sha256'], 'Both binary bytes are identical; freeze the intended comparison pair')
    jobs = []
    seeds = [81] * 5
    for scene in SCENES:
        for repeat, seed in enumerate(seeds, 1):
            for variant in VARIANTS:
                job_id = f'{scene}-{repeat:02d}-seed{seed}-{variant}'
                directory = batch / 'jobs' / job_id
                opts = copy.deepcopy(source_arguments[scene])
                opts.update({'--size': '256', '--spp': '64', '--seed': str(seed), '--timeout': str(args.timeout)})
                opts.update({'--out': str(directory / 'output.png'), '--capture-npy': str(directory / 'raw'),
                             '--write-recipe': str(directory / 'recipe.json'), '--performance-report': str(directory / 'performance.json')})
                command = [binaries[variant]['path'], *[token for pair in opts.items() for token in pair]]
                jobs.append({'id': job_id, 'scene': scene, 'repeat': repeat, 'seed': seed, 'variant': variant,
                             'directory': str(directory), 'command': command})
    identity_path = ROOT / 'identity.json'
    return {
        'schema': 'cell-rt4f-hot-cold-plan-v1', 'mode': 'performance',
        'batch': str(batch), 'canonical_root': str(ROOT), 'repo': str(repo), 'repo_at_plan': repo_state(repo),
        'runner_sha256': sha(Path(__file__)), 'baseline_plan': str(BASELINE), 'baseline_plan_sha256': sha(BASELINE),
        'binary_identity_note': read(identity_path) if identity_path.is_file() else None,
        'binaries': binaries, 'source_files': source_files, 'source_arguments_verbatim': source_arguments,
        'expected_geometry_counts': expected_geometry, 'timeout_seconds': args.timeout,
        'tmpdir': str(batch / 'tmp'), 'jobs': jobs,
        'scope': [
            'Input locator strings are reused verbatim from the warm-cache baseline; no new aliases or cache purge.',
            'Every measurement is a fresh process. Exact order is AoS then hot-cold, five paired repeats per scene.',
            'Binary/input SHA are gates; repository status is recorded only. Independent documentation edits do not invalidate a frozen executable.',
            'Within each binary/scene/seed, numeric payload, recipe and PNG hashes AND bytes must repeat exactly. Timing repetitions are not independent noise seeds.',
            'A1 changes geometry wire layout: trace/profile/prepared identities must differ, resolve/source/parameters must match; PNG and four NPY files must match byte for byte.',
            'All timing fields retain their report scope: host wall clock, not pure BVH, pure traversal, completed upload or GPU timestamps.',
            'The caches were already exercised by the baseline, but OS/driver/pipeline warmness and thermal state are not controlled.',
        ],
    }


def verify_frozen(plan):
    require(sha(BASELINE) == plan['baseline_plan_sha256'], 'Source plan changed')
    require(sha(Path(__file__)) == plan['runner_sha256'], 'Runner changed; do not mix implementations in one batch')
    for value in plan['binaries'].values():
        require(sha(value['path']) == value['sha256'], f'Frozen binary changed: {value["path"]}')
    for path, value in plan['source_files'].items():
        require(Path(path).stat().st_size == value['bytes'] and sha(path) == value['sha256'], f'Frozen source changed: {path}')


def validate_output(plan, job):
    import numpy as np
    directory = Path(job['directory'])
    report = read(directory / 'performance.json')
    recipe_path = directory / 'recipe.json'
    recipe = read(recipe_path)
    metadata = read(directory / 'raw/metadata.json')
    require(report['schema_id'] == 'cell.raytrace_headless_performance' and report['schema_version'] == 1
            and report['profile'] == 'wall-clock-stages-v1' and report['complete'], 'Unexpected/incomplete performance report')
    actual = report['actual_output']
    require((actual['width'], actual['height']) == (256, 256) and actual['invalid_samples'] == 0, 'Invalid dimensions/samples')
    require(actual['target_spp'] == actual['min_spp'] == actual['max_spp'] == actual['mean_spp'] == 64, 'Actual SPP is not 64 everywhere')
    require(report['argv'] == job['command'][1:], 'Report argv does not identify this invocation')
    require(report['frozen_parameters'] == recipe['parameters'], 'Report/recipe parameters differ')
    require(recipe['parameters']['trace']['seed'] == job['seed'], 'Wrong frozen seed')
    require(recipe['parameters']['output']['size'] == [256, 256]
            and recipe['parameters']['output']['samples_per_pixel'] == 64
            and recipe['parameters']['output']['denoise'] == 'off', 'Wrong frozen output request')
    require({key: report['geometry'][key] for key in ('triangles', 'instances', 'referenced_blas')}
            == plan['expected_geometry_counts'][job['scene']], 'Geometry counts changed from the selected source fixture')
    for report_key, recipe_key in [('renderer_profile', 'profile'), ('prepared_input_profile', 'prepared_input_profile'),
                                   ('trace_shader_sha256', 'trace_shader_sha256'), ('resolve_shader_sha256', 'resolve_shader_sha256')]:
        require(report['identity'][report_key] == recipe['renderer'][recipe_key], 'Report/recipe renderer identity mismatch')
    require(report['identity']['base_prepared_input_sha256'] == recipe['base_prepared_input_sha256'], 'Prepared digest mismatch')
    recipe_sha = sha(recipe_path)
    require(report['identity']['frozen_recipe_sha256'] == recipe_sha, 'Report recipe digest mismatch')
    require(metadata['schema_id'] == 'cell.render_numeric_capture' and metadata['schema_version'] == 2
            and metadata['complete'] and metadata['capture']['kind'] == 'raw', 'Invalid raw capture manifest')
    require(metadata['image']['invalid_samples'] == 0 and metadata['image']['width'] == metadata['image']['height'] == 256, 'Invalid capture image')
    require(metadata['requested_target_spp'] == 64, 'Wrong requested capture SPP')
    require(metadata['actual_spp']['min'] == metadata['actual_spp']['max'] == metadata['actual_spp']['mean'] == 64, 'Capture SPP mismatch')
    payload_hashes = {}
    for payload in metadata['files']:
        name = payload['path']
        require(Path(name).name == name and name not in payload_hashes, 'Invalid/duplicate manifest path')
        path = directory / 'raw' / name
        require(path.stat().st_size == payload['bytes'] and sha(path) == payload['sha256'], f'Invalid payload: {path}')
        payload_hashes[name] = payload['sha256']
    require(set(PAYLOADS) <= payload_hashes.keys(), 'Missing raw numeric arrays')
    require(payload_hashes.get('render-job-snapshot.json') == recipe_sha, 'Raw recipe does not match exported recipe')
    shapes = {'beauty-rgba.npy': (256, 256, 4), 'albedo-rgb.npy': (256, 256, 3),
              'normal-rgb.npy': (256, 256, 3), 'samples.npy': (256, 256, 1)}
    for name in PAYLOADS:
        value = np.load(directory / 'raw' / name, allow_pickle=False, mmap_mode='r')
        require(value.shape == shapes[name] and value.dtype == np.dtype('<u4' if name == 'samples.npy' else '<f4'), f'Wrong array layout: {name}')
        require(np.isfinite(value).all(), f'Nonfinite array: {name}')
        if name == 'samples.npy':
            require((value == 64).all(), 'Per-pixel SPP mismatch')
        elif name == 'beauty-rgba.npy':
            require((value[..., :3] >= 0).all() and ((value[..., 3] >= 0) & (value[..., 3] <= 1)).all(), 'Invalid raw radiance/coverage')
    require(all(value is None or isinstance(value, (int, float)) and math.isfinite(value) and value >= 0
                for value in report['wall_seconds'].values()), 'Invalid timing value')
    cache_lines = [line for line in (directory / 'process.log').read_text(errors='replace').splitlines()
                   if 'cache' in line.lower() or 'preview prepared' in line.lower()]
    identity = {key: report['identity'][key] for key in ('renderer_profile', 'prepared_input_profile', 'trace_shader_sha256', 'resolve_shader_sha256', 'base_prepared_input_sha256')}
    if job['variant'] == 'hot-cold':
        reference_directory = directory.with_name(job['id'].removesuffix('-hot-cold') + '-aos')
        compare_exact_directories(reference_directory, directory, cross_variant=True)
    return {
        'payload_sha256': payload_hashes, 'recipe_sha256': recipe_sha, 'png_sha256': sha(directory / 'output.png'),
        'report_sha256': sha(directory / 'performance.json'), 'metadata_sha256': sha(directory / 'raw/metadata.json'),
        'identity': identity, 'geometry': report['geometry'], 'adapter': report['adapter'],
        'actual_output': actual, 'wall_seconds': report['wall_seconds'], 'cache_diagnostic_lines': cache_lines,
    }


def equal_file_bytes(first, second):
    first, second = Path(first), Path(second)
    if first.stat().st_size != second.stat().st_size:
        return False
    with first.open('rb') as a, second.open('rb') as b:
        while True:
            aa, bb = a.read(1024 * 1024), b.read(1024 * 1024)
            if aa != bb:
                return False
            if not aa:
                return True


def report_profile(report):
    identity = report['identity']
    for field in ('renderer_profile', 'prepared_input_profile'):
        require(isinstance(identity[field], str) and identity[field].startswith('cell-pathtrace-'), 'Invalid renderer/profile inventory field: ' + field)
    for field in ('trace_shader_sha256', 'resolve_shader_sha256', 'base_prepared_input_sha256'):
        require(isinstance(identity[field], str) and re.fullmatch('[0-9a-f]{64}', identity[field]), 'Invalid SHA identity: ' + field)
    return {field: identity[field] for field in PROFILE_FIELDS}


def compare_exact_directories(first, second, cross_variant=False):
    first, second = Path(first), Path(second)
    a, b = read(first / 'performance.json'), read(second / 'performance.json')
    ra, rb = read(first / 'recipe.json'), read(second / 'recipe.json')
    pa, pb = report_profile(a), report_profile(b)
    require(pa['resolve_shader_sha256'] == pb['resolve_shader_sha256'], 'Resolve kernel mismatch; refuse A1 attribution')
    if cross_variant:
        for field in ('trace_shader_sha256', 'renderer_profile', 'prepared_input_profile'):
            require(pa[field] != pb[field], 'Expected explicit A1 layout identity change: ' + field)
        require(a['identity']['base_prepared_input_sha256'] != b['identity']['base_prepared_input_sha256'], 'Expected changed prepared digest for HC01 header/layout')
    else:
        require(pa == pb, 'Within-variant compiled kernel/profile inventory changed')
        for field in ('base_prepared_input_sha256', 'frozen_recipe_sha256'):
            require(a['identity'][field] == b['identity'][field], 'Within-variant prepared identity changed: ' + field)
    require(a['frozen_parameters'] == b['frozen_parameters'], 'Frozen parameters mismatch')
    for field in ('model', 'environment', 'camera_selection', 'parameters'):
        require(ra[field] == rb[field], 'Source/parameter receipt mismatch: ' + field)
    require(a['adapter'] == b['adapter'], 'Adapter/backend mismatch')
    for field in ('triangles', 'instances', 'referenced_blas'):
        require(a['geometry'][field] == b['geometry'][field], 'Actual geometry count mismatch: ' + field)
    relative_files = ['output.png', *['raw/' + name for name in PAYLOADS]]
    if not cross_variant:
        relative_files.append('recipe.json')
    exact = {relative: equal_file_bytes(first / relative, second / relative) for relative in relative_files}
    triangles = a['geometry']['triangles']
    retained_delta = b['geometry']['retained_cpu_layout_bytes'] - a['geometry']['retained_cpu_layout_bytes']
    comparison = {'first': str(first), 'second': str(second), 'cross_variant': cross_variant,
                  'exact_bytes': exact, 'profile_inventory_first': pa, 'profile_inventory_second': pb,
                  'source_receipts_equal': True, 'all_frozen_parameters_equal': True,
                  'resolve_shader_equal': True, 'actual_geometry_counts_equal': True,
                  'recipe_byte_comparison': not cross_variant,
                  'memory': {'geometry_payload_bytes_first': 288 * triangles if cross_variant else None,
                             'geometry_payload_bytes_second': 16 + 288 * triangles if cross_variant else None,
                             'expected_geometry_header_delta_bytes': 16 if cross_variant else None,
                             'observed_retained_cpu_delta_bytes': retained_delta,
                             'retained_delta_minus_header_bytes': retained_delta - 16 if cross_variant else None,
                             'note': 'HC01 adds a 16-byte header, not compression; remaining retained delta can include struct metadata and diagnostic-string capacities.'}}
    if not all(exact.values()):
        import numpy as np
        diagnostics = {}
        for name in PAYLOADS:
            old = np.load(first / 'raw' / name, allow_pickle=False)
            new = np.load(second / 'raw' / name, allow_pickle=False)
            require(old.shape == new.shape and old.dtype == new.dtype, 'Drift arrays have incompatible layouts')
            delta = new.astype(np.float64) - old.astype(np.float64)
            diagnostics[name] = {'old_sha256': sha(first / 'raw' / name), 'new_sha256': sha(second / 'raw' / name),
                                 'changed_u32_words': int(np.count_nonzero(old.view(np.uint32) != new.view(np.uint32))),
                                 'numeric_changed_values': int(np.count_nonzero(delta)),
                                 'mse': float(np.mean(delta * delta)), 'mae': float(np.mean(np.abs(delta))),
                                 'maximum_absolute_difference': float(np.max(np.abs(delta))),
                                 'mean_signed_channels': delta.mean(axis=(0, 1)).tolist()}
        diagnostic = {'schema': 'cell-rt4f-layout-drift-v1', 'gate': 'failed', 'comparison': comparison,
                      'numeric_arrays': diagnostics,
                      'note': 'Any PNG or NPY byte drift fails the gate, even if numeric error is tiny or signed-zero only. PNG-only encoding drift also fails; PNG pixels are not separately decoded here.'}
        path = second / ('cross-variant-drift.json' if cross_variant else 'within-variant-drift.json')
        if path.exists():
            require(read(path) == diagnostic, 'Different drift evidence already exists; preserving it')
        else:
            write_new(path, diagnostic)
        raise RuntimeError(f'A1 output byte-equivalence gate failed; numeric drift saved: {path}')
    return comparison


def stable_signature(outputs):
    signature = {key: outputs[key] for key in ('payload_sha256', 'recipe_sha256', 'png_sha256', 'identity', 'adapter')}
    # Retained layout bytes also include diagnostic strings (for example a
    # converter log filename). Keep those measurements, but do not confuse
    # metadata-string capacity changes with changed geometry or render output.
    signature['geometry_structure'] = {key: outputs['geometry'][key]
                                       for key in ('triangles', 'instances', 'referenced_blas', 'bvh')
                                       if key in outputs['geometry']}
    return signature


def perform(plan, repo, batch, resume):
    verify_frozen(plan)
    tmp = Path(plan['tmpdir'])
    tmp.mkdir(exist_ok=True)
    env = os.environ.copy()
    env['TMPDIR'] = str(tmp)
    env['PYTHONDONTWRITEBYTECODE'] = '1'
    stable = {}
    first_directory = {}
    profiles = {}
    for job in plan['jobs']:
        directory = Path(job['directory'])
        result_path = directory / 'result.json'
        key = (job['variant'], job['scene'], job['seed'])
        if directory.exists():
            require(resume and result_path.is_file(), f'Existing/unknown job will not be retried: {directory}')
            result = read(result_path)
            require(result.get('status') == 'complete' and result.get('exit_code') == 0, f'Failed/unknown job will not be retried: {directory}')
            outputs = validate_output(plan, job)
            require(outputs == result['outputs'], f'Completed outputs changed: {directory}')
        else:
            verify_frozen(plan)
            directory.mkdir(parents=True)
            started = {'command': job['command'], 'cwd': str(repo), 'TMPDIR': str(tmp),
                       'binary_sha256': plan['binaries'][job['variant']]['sha256'],
                       'started_unix': time.time(), 'repo_before': repo_state(repo)}
            write_new(directory / 'started.json', started)
            before = time.monotonic()
            try:
                with (directory / 'process.log').open('xb') as log:
                    process = subprocess.run(job['command'], cwd=repo, env=env, stdout=log, stderr=subprocess.STDOUT,
                                             timeout=plan['timeout_seconds'] + 60)
                elapsed = time.monotonic() - before
                require(process.returncode == 0, f'Process exited {process.returncode}: {job["id"]}')
                verify_frozen(plan)
                outputs = validate_output(plan, job)
                result = {'status': 'complete', 'exit_code': process.returncode, 'process_wall_seconds': elapsed,
                          'binary_sha256': started['binary_sha256'], 'repo_after': repo_state(repo), 'outputs': outputs}
            except Exception as error:
                write_new(result_path, {'status': 'failed_or_unknown', 'error': str(error),
                                       'process_wall_seconds': time.monotonic() - before, 'repo_after': repo_state(repo)})
                raise
            write_new(result_path, result)
        profile = {field: outputs['identity'][field] for field in PROFILE_FIELDS}
        require(job['variant'] not in profiles or profiles[job['variant']] == profile, 'Per-binary report profile inventory changed')
        profiles[job['variant']] = profile
        signature = stable_signature(outputs)
        if key in stable:
            compare_exact_directories(first_directory[key], directory)
            require(signature == stable[key], f'Within-binary/scene/seed output instability: {job["id"]}')
        else:
            first_directory[key] = directory
        stable[key] = signature
        print(f'{job["id"]}: validated {result["process_wall_seconds"]:.3f}s process wall', flush=True)
    print('All jobs complete. Run the analyze subcommand for qualified timings and exact output-equivalence evidence.', flush=True)


def distribution(values):
    return {'n': len(values), 'values': values, 'min': min(values), 'p50': statistics.median(values), 'range': [min(values), max(values)],
            'max': max(values), 'mean': statistics.mean(values), 'stdev': statistics.stdev(values) if len(values) > 1 else None}


def analyze(plan, repo, batch):
    require(not (batch / 'analysis.json').exists(), 'analysis.json exists; no overwrite')
    results, groups, profiles = {}, {}, {}
    for job in plan['jobs']:
        result = read(Path(job['directory']) / 'result.json')
        require(result.get('status') == 'complete' and result.get('exit_code') == 0, f'Incomplete job: {job["id"]}')
        outputs = validate_output(plan, job)
        require(outputs == result['outputs'], f'Outputs changed since validation: {job["id"]}')
        require(result['binary_sha256'] == plan['binaries'][job['variant']]['sha256'], 'Wrong binary identity')
        profile = {field: outputs['identity'][field] for field in PROFILE_FIELDS}
        require(job['variant'] not in profiles or profiles[job['variant']] == profile, 'Per-binary report profile inventory changed')
        profiles[job['variant']] = profile
        results[job['id']] = result
        groups.setdefault((job['scene'], job['variant']), []).append(job)
    within, across, scenes = [], [], {}
    for key, jobs in groups.items():
        require(len(jobs) == 5, 'Expected five repeated processes per scene/variant')
        first = jobs[0]
        signature = stable_signature(results[first['id']]['outputs'])
        for job in jobs[1:]:
            within.append(compare_exact_directories(first['directory'], job['directory']))
            require(stable_signature(results[job['id']]['outputs']) == signature, 'Within-variant instability: ' + job['id'])
    for scene in SCENES:
        old, new = groups[(scene, 'aos')], groups[(scene, 'hot-cold')]
        pairs = []
        for a, b in zip(old, new):
            require(a['repeat'] == b['repeat'] and a['seed'] == b['seed'] == 81, 'Unpaired repeat/seed')
            comparison = compare_exact_directories(a['directory'], b['directory'], cross_variant=True)
            across.append(comparison)
            pairs.append(comparison)
        timings = {}
        fields = ('source_load_and_prepare', 'run_entry_to_png_publication',
                  'render_job_new_host_call', 'sampling_to_target_and_final_readback')
        for variant in VARIANTS:
            jobs = groups[(scene, variant)]
            timings[variant] = {field: distribution([results[job['id']]['outputs']['wall_seconds'][field] for job in jobs]) for field in fields}
            timings[variant]['process_wall_seconds'] = distribution([results[job['id']]['process_wall_seconds'] for job in jobs])
        ratios = {field: timings['aos'][field]['p50'] / timings['hot-cold'][field]['p50']
                  if timings['hot-cold'][field]['p50'] > 0 else None for field in timings['aos']}
        scenes[scene] = {'timings': timings, 'aos_over_hot_cold_p50_ratio': ratios,
                         'retained_cpu_delta_bytes': distribution([pair['memory']['observed_retained_cpu_delta_bytes'] for pair in pairs]),
                         'header_payload_delta_bytes': 16, 'memory_compression_claim': False,
                         'geometry_by_variant': {variant: results[groups[(scene, variant)][0]['id']]['outputs']['geometry'] for variant in VARIANTS},
                         'exact_png_and_four_npy_bytes_across_all_repeats_and_variants': True}
    write_new(batch / 'analysis.json', {
        'schema': 'cell-rt4f-hot-cold-analysis-v1', 'plan_sha256': sha(batch / 'plan.json'),
        'repo_at_analysis': repo_state(repo), 'binaries': plan['binaries'], 'actual_report_profile_inventory': profiles,
        'within_variant_comparisons': within, 'across_variant_comparisons': across, 'scenes': scenes,
        'kernel_scope': {'trace_sha': 'Required different: HC01 geometry-load implementation is versioned.',
                         'resolve_sha': 'Required identical.',
                         'source_and_parameters': 'All source receipts, camera selection and frozen parameters must match.',
                         'prepared_identity': 'Required different due to header/layout; both profiles must match their own frozen recipe.',
                         'limitation': 'The runner inventories compiled identities and enforces finite output equality; it cannot prove by SHA alone that every trace-source change is layout-only.'},
        'limitations': [
            'HC01 retains all 288 bytes per triangle and adds a 16-byte header. Retained CPU metadata may also change slightly; this is not memory compression.',
            'Cross-layout recipe files are not required to match byte-for-byte. Only their parameters/model/environment/camera selection are compared across layouts.',
            'Any PNG/four-NPY byte difference is recorded numerically and then fails; no tolerance silently accepts drift.',
            'All timings are existing host-wall stages, not pure BVH/traversal, GPU timestamps, CPU utilization or completed upload time.',
            'Warm source paths and fresh alternating processes do not control OS/driver cache, thermal state or concurrent system work; five repeats are descriptive.',
            'Repository state is recorded only; frozen binary/input bytes and actual report identities qualify the executed comparison.',
        ],
    })
    print(f'Wrote {batch / "analysis.json"}')
    print(json.dumps({scene: {'p50_ratios': row['aos_over_hot_cold_p50_ratio'],
                              'retained_cpu_delta_bytes': row['retained_cpu_delta_bytes']} for scene, row in scenes.items()}, indent=2))


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument('action', choices=('plan', 'run', 'analyze'), nargs='?', default='plan')
    parser.add_argument('--repo', required=True)
    parser.add_argument('--batch', required=True)
    parser.add_argument('--resume', action='store_true')
    parser.add_argument('--timeout', type=int, default=900)
    args = parser.parse_args()
    repo = Path(args.repo).resolve()
    require((repo / 'arena/raytrace/src/bin/headless.rs').is_file(), 'Explicit --repo must identify Cell')
    require(args.timeout > 0, 'Timeout must be positive')
    batch = batch_path(args.batch)
    if args.action == 'plan':
        print(json.dumps(make_plan(args, repo, batch, False), indent=2))
        return
    if args.action == 'run' and not batch.exists():
        plan = make_plan(args, repo, batch, True)
        batch.mkdir(parents=True)
        write_new(batch / 'plan.json', plan)
    else:
        require((batch / 'plan.json').is_file(), 'Existing batch has no complete plan; choose a new batch')
        plan = read(batch / 'plan.json')
        require(plan['repo'] == str(repo) and plan['mode'] == 'performance' and plan['batch'] == str(batch), 'Batch/repository/mode mismatch')
        require(args.action != 'run' or args.resume, 'Batch exists; use --resume to skip only complete verified jobs')
        require(args.action != 'run' or args.timeout == plan['timeout_seconds'], 'Resume uses the frozen timeout; choose a new batch to change it')
    if args.action == 'run':
        perform(plan, repo, batch, args.resume)
    else:
        analyze(plan, repo, batch)


if __name__ == '__main__':
    try:
        main()
    except Exception as error:
        print(f'ERROR: {error}', file=sys.stderr)
        raise SystemExit(1)
