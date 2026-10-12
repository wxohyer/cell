#!/usr/bin/env python3
"""RT4d: frozen median vs SAH, serial fresh processes and raw numeric comparison.

Nothing renders by default. Examples (supply the actual explicit checkout):
  python3 compare.py plan --repo /Volumes/App/worktrees/ca75/Cell --batch perf-01
  python3 compare.py run --repo /Volumes/App/worktrees/ca75/Cell --batch perf-01
  python3 compare.py analyze --repo /Volumes/App/worktrees/ca75/Cell --batch perf-01

Main mode: three scenes, five median/SAH pairs per scene, 256x256, 64 SPP,
seed 81. Optional independent batch: add --mode quality for four additional
seeds 82/83/84/85, one median/SAH pair per scene and seed (24 processes).
Both binaries must be frozen at headless-median/headless-sah before run.
The existing baseline source paths are used verbatim; no alias copying, cache
purge, builds, repository writes or concurrent GPU processes occur here.
--resume skips only complete, revalidated jobs; failed/unknown jobs are refused.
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

ROOT = Path('/Volumes/App/codex/Cell-raytrace-qa/rt4d/current')
BASELINE = Path('/Volumes/App/codex/Cell-raytrace-qa/rt4a/runs/baseline-m33-clean/plan.json')
SCENES = ('cornell', 'rover', 'instances')
VARIANTS = ('median', 'sah')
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
        path = ROOT / f'headless-{variant}'
        ready = path.is_file() and os.access(path, os.X_OK)
        require(ready or not require_binaries, f'Freeze executable first: {path}')
        binaries[variant] = {'path': str(path), 'sha256': sha(path) if ready else None, 'ready': ready}
    if require_binaries:
        require(binaries['median']['sha256'] != binaries['sah']['sha256'], 'Both binary bytes are identical; freeze the intended comparison pair')
    jobs = []
    seeds = [81] * 5 if args.mode == 'performance' else [82, 83, 84, 85]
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
        'schema': 'cell-rt4d-builder-comparison-plan-v1', 'mode': args.mode,
        'batch': str(batch), 'canonical_root': str(ROOT), 'repo': str(repo), 'repo_at_plan': repo_state(repo),
        'runner_sha256': sha(Path(__file__)), 'baseline_plan': str(BASELINE), 'baseline_plan_sha256': sha(BASELINE),
        'binary_identity_note': read(identity_path) if identity_path.is_file() else None,
        'binaries': binaries, 'source_files': source_files, 'source_arguments_verbatim': source_arguments,
        'expected_geometry_counts': expected_geometry, 'timeout_seconds': args.timeout,
        'tmpdir': str(batch / 'tmp'), 'jobs': jobs,
        'scope': [
            'Input locator strings are reused verbatim from the warm-cache baseline; no new aliases or cache purge.',
            'Every measurement is a fresh process. Exact order is median then SAH, five paired repeats per scene in performance mode.',
            'Binary/input SHA are gates; repository status is recorded only. Independent documentation edits do not invalidate a frozen executable.',
            'Within each binary/scene/seed, numeric payload, recipe and PNG hashes must repeat exactly. Timing repetitions are not independent noise seeds.',
            'Cross-builder recipes/beauty need not have identical hashes: topology, emitted-light CDF order and distance ties can differ.',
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
    if job['variant'] == 'sah':
        reference_directory = directory.with_name(job['id'].removesuffix('-sah')+'-median')
        reference_report = read(reference_directory/'performance.json')
        reference_recipe = read(reference_directory/'recipe.json')
        for field in ('trace_shader_sha256','resolve_shader_sha256'):
            require(report['identity'][field] == reference_report['identity'][field], 'Cross-builder kernel mismatch; no SAH-only attribution')
        require(report['frozen_parameters'] == reference_report['frozen_parameters'], 'Cross-builder frozen parameters mismatch')
        for field in ('model','environment','camera_selection'):
            require(recipe[field] == reference_recipe[field], 'Cross-builder source receipt mismatch: '+field)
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
    return {
        'payload_sha256': payload_hashes, 'recipe_sha256': recipe_sha, 'png_sha256': sha(directory / 'output.png'),
        'report_sha256': sha(directory / 'performance.json'), 'metadata_sha256': sha(directory / 'raw/metadata.json'),
        'identity': identity, 'geometry': report['geometry'], 'adapter': report['adapter'],
        'actual_output': actual, 'wall_seconds': report['wall_seconds'], 'cache_diagnostic_lines': cache_lines,
    }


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
        signature = stable_signature(outputs)
        if key in stable:
            require(signature == stable[key], f'Within-binary/scene/seed output instability: {job["id"]}')
        stable[key] = signature
        print(f'{job["id"]}: validated {result["process_wall_seconds"]:.3f}s process wall', flush=True)
    print('All jobs complete. Run the analyze subcommand for paired timings and NPY differences.', flush=True)


def distribution(values):
    return {'n': len(values), 'values': values, 'min': min(values), 'median': statistics.median(values),
            'max': max(values), 'mean': statistics.mean(values), 'stdev': statistics.stdev(values) if len(values) > 1 else None}


def numeric_comparison(median_job, sah_job):
    import numpy as np
    old_root, new_root = Path(median_job['directory']), Path(sah_job['directory'])
    old_recipe, new_recipe = read(old_root / 'recipe.json'), read(new_root / 'recipe.json')
    for key in ('model', 'environment', 'camera_selection', 'parameters'):
        require(old_recipe[key] == new_recipe[key], f'Unmatched source/camera/settings across builders: {key}')
    row = {'seed': median_job['seed'], 'reference_note': 'Median finite-SPP counterpart, not a physical ground truth.',
           'renderer_identity_equal': old_recipe['renderer'] == new_recipe['renderer'],
           'prepared_digest_equal': old_recipe['base_prepared_input_sha256'] == new_recipe['base_prepared_input_sha256'],
           'recipe_hash_equal': sha(old_root / 'recipe.json') == sha(new_root / 'recipe.json'), 'arrays': {}}
    for name in PAYLOADS:
        a = np.load(old_root / 'raw' / name, allow_pickle=False).astype(np.float64)
        b = np.load(new_root / 'raw' / name, allow_pickle=False).astype(np.float64)
        delta = b - a
        row['arrays'][name] = {'median_sha256': sha(old_root / 'raw' / name), 'sah_sha256': sha(new_root / 'raw' / name),
                              'byte_equal': sha(old_root / 'raw' / name) == sha(new_root / 'raw' / name),
                              'mse': float(np.mean(delta * delta)), 'mae': float(np.mean(np.abs(delta))),
                              'max_abs': float(np.max(np.abs(delta))), 'changed_values': int(np.count_nonzero(delta)),
                              'mean_signed_channels': delta.mean(axis=(0, 1)).tolist()}
        if name == 'beauty-rgba.npy':
            rgb_delta = delta[..., :3]
            weights = np.array([0.2126, 0.7152, 0.0722])
            means = [value[..., :3].mean(axis=(0, 1)) for value in (a, b)]
            luminance = [float(np.dot(mean, weights)) for mean in means]
            row['beauty'] = {'rgb_mse': float(np.mean(rgb_delta * rgb_delta)),
                             'rgb_rmse': float(np.sqrt(np.mean(rgb_delta * rgb_delta))),
                             'mean_rgb_median': means[0].tolist(), 'mean_rgb_sah': means[1].tolist(),
                             'mean_luminance_median': luminance[0], 'mean_luminance_sah': luminance[1],
                             'mean_luminance_sah_minus_median': luminance[1] - luminance[0],
                             'coverage_mse': float(np.mean(delta[..., 3] ** 2)),
                             'coverage_mae': float(np.mean(np.abs(delta[..., 3]))),
                             'coverage_max_abs': float(np.max(np.abs(delta[..., 3]))),
                             'coverage_changed_pixels': int(np.count_nonzero(delta[..., 3])),
                             'mean_coverage_median': float(a[..., 3].mean()), 'mean_coverage_sah': float(b[..., 3].mean())}
    return row


def analyze(plan, repo, batch):
    import numpy as np
    require(not (batch / 'analysis.json').exists(), 'analysis.json exists; no overwrite')
    results, groups = {}, {}
    for job in plan['jobs']:
        result = read(Path(job['directory']) / 'result.json')
        require(result.get('status') == 'complete' and result.get('exit_code') == 0, f'Incomplete job: {job["id"]}')
        outputs = validate_output(plan, job)
        require(outputs == result['outputs'], f'Outputs changed since validation: {job["id"]}')
        require(result['binary_sha256'] == plan['binaries'][job['variant']]['sha256'], 'Wrong run binary identity')
        results[job['id']] = result
        groups.setdefault((job['scene'], job['variant'], job['seed']), []).append(job)
    stability = []
    for key, jobs in groups.items():
        signatures = [stable_signature(results[job['id']]['outputs']) for job in jobs]
        require(all(item == signatures[0] for item in signatures), f'Within-binary output instability: {key}')
        stability.append({'scene': key[0], 'variant': key[1], 'seed': key[2], 'repetitions': len(jobs),
                          'exact_repeat_verified': len(jobs) > 1, 'signature': signatures[0]})
    scenes = {}
    for scene in SCENES:
        seed_values = sorted({job['seed'] for job in plan['jobs'] if job['scene'] == scene})
        paired = [numeric_comparison(groups[(scene, 'median', seed)][0], groups[(scene, 'sah', seed)][0]) for seed in seed_values]
        timing = {}
        for variant in VARIANTS:
            jobs = [job for job in plan['jobs'] if job['scene'] == scene and job['variant'] == variant]
            fields = results[jobs[0]['id']]['outputs']['wall_seconds']
            timing[variant] = {field: distribution([results[job['id']]['outputs']['wall_seconds'][field] for job in jobs])
                               for field, value in fields.items() if value is not None}
            timing[variant]['process_wall_seconds'] = distribution([results[job['id']]['process_wall_seconds'] for job in jobs])
        ratios = {field: timing['median'][field]['median'] / timing['sah'][field]['median']
                  if timing['sah'][field]['median'] > 0 else None for field in timing['median'] if field in timing['sah']}
        deltas = [pair['beauty']['mean_luminance_sah_minus_median'] for pair in paired]
        scenes[scene] = {'timings': timing, 'median_over_sah_median_wall_ratio': ratios,
                         'paired_numeric': paired, 'paired_luminance_delta_mean': statistics.mean(deltas),
                         'paired_luminance_delta_seed_sem': statistics.stdev(deltas) / math.sqrt(len(deltas)) if len(deltas) > 1 else None,
                         'geometry_by_variant': {variant: results[groups[(scene, variant, seed_values[0])][0]['id']]['outputs']['geometry'] for variant in VARIANTS},
                         'identity_by_variant': {variant: results[groups[(scene, variant, seed_values[0])][0]['id']]['outputs']['identity'] for variant in VARIANTS}}
    write_new(batch / 'analysis.json', {
        'schema': 'cell-rt4d-builder-comparison-analysis-v1', 'mode': plan['mode'], 'plan_sha256': sha(batch / 'plan.json'),
        'repo_at_analysis': repo_state(repo), 'binaries': plan['binaries'], 'numpy_version': np.__version__,
        'within_binary_stability': stability, 'scenes': scenes,
        'limitations': [
            'Cross-builder NPY differences describe finite-SPP output differences. Neither builder is a physical reference; this does not establish absence of bias.',
            'Tree reordering may change emissive CDF ordering and equal-distance hit selection. Cross-builder recipe/beauty bit equality is not required.',
            'Raw beauty is premultiplied linear HDR; coverage is measured separately. Albedo/normal are raw sample means; no renormalization or alpha division is applied.',
            'Five seed-81 repeats measure process timing and determinism, not five independent radiometric estimates. Optional four-seed SEM is descriptive only.',
            'Exact order is median then SAH. Cache/thermal/driver effects remain possible; no cold-cache or GPU-timestamp claim.',
            'Timing stages retain host-report scope and are not summed as though independent GPU durations. New geometry.bvh statistics are optional; old reports may omit them.',
            'Repository changes are recorded but not a failure gate; frozen executable bytes, source bytes and produced renderer/profile identities qualify this run.',
        ],
    })
    print(f'Wrote {batch / "analysis.json"}')
    print(json.dumps({scene: {'timing_ratio_median_over_sah': value['median_over_sah_median_wall_ratio'],
                              'paired_luminance_delta_mean': value['paired_luminance_delta_mean']}
                      for scene, value in scenes.items()}, indent=2))


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument('action', choices=('plan', 'run', 'analyze'), nargs='?', default='plan')
    parser.add_argument('--repo', required=True)
    parser.add_argument('--batch', required=True)
    parser.add_argument('--mode', choices=('performance', 'quality'), default='performance')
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
        require(plan['repo'] == str(repo) and plan['mode'] == args.mode and plan['batch'] == str(batch), 'Batch/repository/mode mismatch')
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
