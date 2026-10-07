#!/usr/bin/env python3
"""RT4g: one frozen executable, explicit Compact4 versus Extended8 storage ABI.

Default plan is read-only and starts no renderer:
  python3 compare-abi.py plan --repo /Volumes/App/worktrees/ca75/Cell --batch abi-01
  python3 compare-abi.py run --repo /Volumes/App/worktrees/ca75/Cell --batch abi-01
  python3 compare-abi.py analyze --repo /Volumes/App/worktrees/ca75/Cell --batch abi-01

Root freezes exactly one executable at /rt4g/headless-abi before run. Three
existing warm-source scenes, five Compact4/Extended8 pairs each, 30 serial fresh
processes, 256x256, 64 SPP, seed 81. Only --buffer-abi selects the layout.
Source receipts, ALL frozen parameters, Prepared profile/digest and resolve SHA
must match. Renderer profiles and trace SHA must differ between ABIs; each ABI's
actual compiled identity must remain stable across all scenes/repeats.
Reported requested/resolved ABI, actual device storage limit >= 8, scene counts
3/7 and total storage counts 4/8 are mandatory metadata gates. CPU retained bytes
must match. Per-buffer payload and logical descriptor bytes are mandatory;
empty Extended8 light binding 5 must have zero payload and an 80-byte descriptor.
Descriptor bytes are Buffer::size() logical sizes, not driver/RSS memory. PNG/four NPY bytes match within/across ABIs; recipe
bytes match within ABI and only renderer profile/trace hash may differ across.
Any output-byte drift is diagnosed then fails; no tolerance accepts it. All
stages are host wall times, not pure GPU timings. No builds, source edits, cache
purge, overwrite or unknown-outcome retries. --resume revalidates completion.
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

ROOT = Path('/Volumes/App/codex/Cell-raytrace-qa/rt4g')
BASELINE = Path('/Volumes/App/codex/Cell-raytrace-qa/rt4a/runs/baseline-m33-clean/plan.json')
SCENES = ('cornell', 'rover', 'instances')
VARIANTS = ('compact4', 'extended8')
BINARY_NAME = 'headless-abi'
RENDERER_PROFILE_PREFIX = 'cell-pathtrace-ggx-ms-smooth-schlick-power-source-alpha-sah16-fixed-sampling-display-normal-mask-filter-v1-primary-mips-float-guides-'
RENDERER_PROFILES = {abi: RENDERER_PROFILE_PREFIX + abi + '-v2' for abi in VARIANTS}
RESOURCE_COUNTS = {'compact4': (3, 4), 'extended8': (7, 8)}
EMPTY_LIGHT_MINIMUM_BYTES = 80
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
    path = ROOT / BINARY_NAME
    ready = path.is_file() and not path.is_symlink() and os.access(path, os.X_OK)
    require(ready or not require_binaries, f'Freeze one regular executable first: {path}')
    binary = {'path': str(path), 'sha256': sha(path) if ready else None, 'ready': ready}
    jobs = []
    seeds = [81] * 5
    for scene in SCENES:
        for repeat, seed in enumerate(seeds, 1):
            for variant in VARIANTS:
                job_id = f'{scene}-{repeat:02d}-seed{seed}-{variant}'
                directory = batch / 'jobs' / job_id
                opts = copy.deepcopy(source_arguments[scene])
                opts.update({'--size': '256', '--spp': '64', '--seed': str(seed), '--timeout': str(args.timeout), '--buffer-abi': variant})
                opts.update({'--out': str(directory / 'output.png'), '--capture-npy': str(directory / 'raw'),
                             '--write-recipe': str(directory / 'recipe.json'), '--performance-report': str(directory / 'performance.json')})
                command = [binary['path'], *[token for pair in opts.items() for token in pair]]
                jobs.append({'id': job_id, 'scene': scene, 'repeat': repeat, 'seed': seed, 'variant': variant,
                             'directory': str(directory), 'command': command})
    require(len(jobs) == 30, 'Expected exactly three scenes and five ABI pairs per scene')
    identity_path = ROOT / 'identity.json'
    return {
        'schema': 'cell-rt4g-abi-plan-v1', 'mode': 'performance',
        'batch': str(batch), 'canonical_root': str(ROOT), 'repo': str(repo), 'repo_at_plan': repo_state(repo),
        'runner_sha256': sha(Path(__file__)), 'baseline_plan': str(BASELINE), 'baseline_plan_sha256': sha(BASELINE),
        'binary_identity_note': read(identity_path) if identity_path.is_file() else None,
        'binary': binary, 'source_files': source_files, 'source_arguments_verbatim': source_arguments,
        'expected_geometry_counts': expected_geometry, 'timeout_seconds': args.timeout,
        'tmpdir': str(batch / 'tmp'), 'jobs': jobs,
        'scope': [
            'Input locator strings are reused verbatim from the warm-cache baseline; no new aliases or cache purge.',
            'Every measurement is a fresh process. Exact order is compact4 then extended8, five paired repeats per scene; one executable and 30 total processes.',
            'Binary/input SHA are gates; repository status is recorded only. Independent documentation edits do not invalidate a frozen executable.',
            'Within each ABI/scene/seed, numeric payload, recipe and PNG hashes AND bytes must repeat exactly. Timing repetitions are not independent noise seeds.',
            'Only the runtime ABI flag changes: renderer profile/trace SHA must differ; Prepared profile/digest, resolve, source and parameters must match; PNG/four NPY files must match byte for byte.',
            'Actual device limits and scene/storage resource counts are metadata checks, not another microbenchmark. Retained CPU bytes must match.',
            'Per-buffer payload and Buffer::size() descriptor bytes are reported metadata. Nonempty descriptor equals payload; empty light binding 5 has an 80-byte minimum. These are not driver/RSS memory measurements.',
            'All timing fields retain their report scope: host wall clock, not pure BVH, pure traversal, completed upload or GPU timestamps.',
            'The caches were already exercised by the baseline, but OS/driver/pipeline warmness and thermal state are not controlled.',
        ],
    }


def verify_frozen(plan):
    require(sha(BASELINE) == plan['baseline_plan_sha256'], 'Source plan changed')
    require(sha(Path(__file__)) == plan['runner_sha256'], 'Runner changed; do not mix implementations in one batch')
    binary = plan['binary']
    path = Path(binary['path'])
    require(path == ROOT / BINARY_NAME and not path.is_symlink() and os.access(path, os.X_OK), 'Frozen executable path/type changed')
    require(sha(path) == binary['sha256'], f'Frozen binary changed: {path}')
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
    validate_layout(report, job['variant'])
    require(report['identity']['executable_path'] == plan['binary']['path'], 'Report executable path differs from the single frozen binary')
    require(report['identity']['input_recipe_path'] is None, 'This batch must exercise the fixed source inputs')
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
    if job['variant'] == 'extended8':
        reference_directory = directory.with_name(job['id'].removesuffix('-extended8') + '-compact4')
        compare_exact_directories(reference_directory, directory, cross_variant=True)
    return {
        'payload_sha256': payload_hashes, 'recipe_sha256': recipe_sha, 'png_sha256': sha(directory / 'output.png'),
        'report_sha256': sha(directory / 'performance.json'), 'metadata_sha256': sha(directory / 'raw/metadata.json'),
        'identity': identity, 'geometry': report['geometry'], 'adapter': report['adapter'],
        'buffer_layout': report['buffer_layout'],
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


def validate_layout(report, abi):
    require(abi in VARIANTS, 'Unknown ABI in report')
    layout = report['buffer_layout']
    require(layout['requested'] == layout['resolved'] == abi and layout['request_source'] == 'cli', 'Requested/resolved ABI is not the explicit CLI choice')
    limit = layout['device_max_storage_buffers_per_shader_stage']
    require(type(limit) is int and limit >= 8, 'Actual created device must expose at least eight storage bindings')
    scene_count, storage_count = RESOURCE_COUNTS[abi]
    require(type(layout['scene_buffer_count']) is int and layout['scene_buffer_count'] == scene_count, 'Incorrect scene buffer count')
    require(type(layout['storage_buffer_count']) is int and layout['storage_buffer_count'] == storage_count, 'Incorrect storage buffer count')
    require(report['identity']['renderer_profile'] == RENDERER_PROFILES[abi], 'Renderer profile is not the exact ABI version')
    retained = report['geometry']['retained_cpu_layout_bytes']
    require(type(retained) is int and retained > 0, 'Invalid retained CPU byte inventory')
    scene_buffer_inventory(report)


def scene_buffer_inventory(report):
    abi = report['buffer_layout']['resolved']
    expected_count = RESOURCE_COUNTS[abi][0]
    rows = report['buffer_layout']['scene_buffers']
    require(isinstance(rows, list) and len(rows) == expected_count, 'Missing actual scene buffer size inventory')
    by_binding = {}
    for row in rows:
        binding, payload, descriptor = (row[key] for key in ('binding', 'payload_bytes', 'buffer_descriptor_bytes'))
        require(type(binding) is int and binding not in by_binding, 'Duplicate/noninteger scene binding')
        require(type(payload) is int and payload >= 0, 'Invalid scene payload size')
        require(type(descriptor) is int and descriptor > 0 and descriptor >= payload, 'Invalid logical buffer descriptor size')
        require(payload == 0 or descriptor == payload, 'Nonempty scene descriptor differs from payload bytes')
        if abi == 'extended8' and binding == 5 and payload == 0:
            require(descriptor == EMPTY_LIGHT_MINIMUM_BYTES, 'Empty Extended8 light buffer must have an 80-byte descriptor')
        by_binding[binding] = {'payload_bytes': payload, 'buffer_descriptor_bytes': descriptor}
    require(set(by_binding) == set(range(1, expected_count + 1)), 'Actual scene binding indices mismatch')
    return {'by_binding': by_binding,
            'payload_bytes': sum(row['payload_bytes'] for row in rows),
            'buffer_descriptor_bytes': sum(row['buffer_descriptor_bytes'] for row in rows),
            'empty_minimum_padding_bytes': sum(row['buffer_descriptor_bytes'] for row in rows if row['payload_bytes'] == 0),
            'empty_light_minimum_observed': abi == 'extended8' and by_binding[5]['payload_bytes'] == 0}


def compare_exact_directories(first, second, cross_variant=False):
    first, second = Path(first), Path(second)
    a, b = read(first / 'performance.json'), read(second / 'performance.json')
    ra, rb = read(first / 'recipe.json'), read(second / 'recipe.json')
    pa, pb = report_profile(a), report_profile(b)
    abi_a, abi_b = a['buffer_layout']['resolved'], b['buffer_layout']['resolved']
    validate_layout(a, abi_a)
    validate_layout(b, abi_b)
    require(pa['resolve_shader_sha256'] == pb['resolve_shader_sha256'], 'Resolve kernel mismatch; refuse ABI attribution')
    require(pa['prepared_input_profile'] == pb['prepared_input_profile'], 'Canonical Prepared profile changed')
    require(a['identity']['base_prepared_input_sha256'] == b['identity']['base_prepared_input_sha256'], 'Canonical Prepared digest changed')
    if cross_variant:
        require((abi_a, abi_b) == VARIANTS, 'Expected a compact4/extended8 pair')
        for field in ('trace_shader_sha256', 'renderer_profile'):
            require(pa[field] != pb[field], 'Expected ABI-specific identity difference: ' + field)
        # All recipe fields other than these two compiled-layout identities agree.
        normalized_a, normalized_b = copy.deepcopy(ra), copy.deepcopy(rb)
        for recipe in (normalized_a, normalized_b):
            for field in ('profile', 'trace_shader_sha256'):
                recipe['renderer'].pop(field)
        require(normalized_a == normalized_b, 'Cross-ABI recipe differs outside renderer profile/trace hash')
    else:
        require(abi_a == abi_b and pa == pb, 'Within-ABI compiled kernel/profile inventory changed')
        require(a['identity']['frozen_recipe_sha256'] == b['identity']['frozen_recipe_sha256'], 'Within-ABI recipe identity changed')
    require(a['frozen_parameters'] == b['frozen_parameters'], 'Frozen parameters mismatch')
    for field in ('model', 'environment', 'camera_selection', 'parameters'):
        require(ra[field] == rb[field], 'Source/parameter receipt mismatch: ' + field)
    require(a['adapter'] == b['adapter'], 'Adapter/backend mismatch')
    require(a['buffer_layout']['device_max_storage_buffers_per_shader_stage'] == b['buffer_layout']['device_max_storage_buffers_per_shader_stage'], 'Actual device limit changed')
    require(a['geometry'] == b['geometry'], 'Geometry/BVH/retained CPU layout changed')
    relative_files = ['output.png', *['raw/' + name for name in PAYLOADS]]
    if not cross_variant:
        relative_files.append('recipe.json')
    exact = {relative: equal_file_bytes(first / relative, second / relative) for relative in relative_files}
    retained_delta = b['geometry']['retained_cpu_layout_bytes'] - a['geometry']['retained_cpu_layout_bytes']
    scene_delta = b['buffer_layout']['scene_buffer_count'] - a['buffer_layout']['scene_buffer_count']
    storage_delta = b['buffer_layout']['storage_buffer_count'] - a['buffer_layout']['storage_buffer_count']
    buffers_a, buffers_b = scene_buffer_inventory(a), scene_buffer_inventory(b)
    require(buffers_a['payload_bytes'] == buffers_b['payload_bytes'], 'Total canonical payload bytes changed between ABIs')
    descriptor_delta = buffers_b['buffer_descriptor_bytes'] - buffers_a['buffer_descriptor_bytes']
    padding_delta = buffers_b['empty_minimum_padding_bytes'] - buffers_a['empty_minimum_padding_bytes']
    require(descriptor_delta == padding_delta, 'Descriptor delta is not solely empty-buffer minima')
    if cross_variant:
        compact, extended = buffers_a['by_binding'], buffers_b['by_binding']
        require(compact[1]['payload_bytes'] == extended[1]['payload_bytes'], 'Triangle payload size changed')
        require(compact[2]['payload_bytes'] == sum(extended[index]['payload_bytes'] for index in (2, 3, 4, 5)), 'Record payload split is incomplete')
        require(compact[3]['payload_bytes'] == sum(extended[index]['payload_bytes'] for index in (6, 7)), 'Texel/energy payload split is incomplete')
    require(retained_delta == 0, 'ABI selection changed retained CPU bytes')
    require(scene_delta == storage_delta == (4 if cross_variant else 0), 'Unexpected additional resource count')
    comparison = {'first': str(first), 'second': str(second), 'cross_variant': cross_variant,
                  'exact_bytes': exact, 'profile_inventory_first': pa, 'profile_inventory_second': pb,
                  'source_receipts_equal': True, 'all_frozen_parameters_equal': True,
                  'prepared_profile_and_digest_equal': True, 'resolve_shader_equal': True,
                  'actual_geometry_and_retained_cpu_equal': True,
                  'recipe_byte_comparison': not cross_variant,
                  'buffer_layout_first': a['buffer_layout'], 'buffer_layout_second': b['buffer_layout'],
                  'resources': {'additional_scene_buffers': scene_delta, 'additional_storage_buffers': storage_delta,
                                'observed_retained_cpu_delta_bytes': retained_delta,
                                'scene_buffers_first': buffers_a, 'scene_buffers_second': buffers_b,
                                'observed_buffer_descriptor_delta_bytes': descriptor_delta,
                                'observed_empty_minimum_padding_delta_bytes': padding_delta,
                                'empty_light_minimum_bytes_contract': EMPTY_LIGHT_MINIMUM_BYTES,
                                'buffer_descriptor_bytes_reported': True, 'driver_memory_bytes_measured': False,
                                'note': 'Counts, payload, Buffer::size() descriptor bytes and CPU retention come from each report. Descriptor delta must equal empty-buffer padding delta; these logical sizes do not measure driver memory/RSS.'}}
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
        diagnostic = {'schema': 'cell-rt4g-abi-drift-v1', 'gate': 'failed', 'comparison': comparison,
                      'numeric_arrays': diagnostics,
                      'note': 'Any PNG or NPY byte drift fails the gate, even if numeric error is tiny or signed-zero only. PNG-only encoding drift also fails; PNG pixels are not separately decoded here.'}
        path = second / ('cross-variant-drift.json' if cross_variant else 'within-variant-drift.json')
        if path.exists():
            require(read(path) == json.loads(json.dumps(diagnostic, allow_nan=False)), 'Different drift evidence already exists; preserving it')
        else:
            write_new(path, diagnostic)
        raise RuntimeError(f'ABI output byte-equivalence gate failed; numeric drift saved: {path}')
    return comparison


def stable_signature(outputs):
    return {key: outputs[key] for key in ('payload_sha256', 'recipe_sha256', 'png_sha256',
                                         'identity', 'adapter', 'geometry', 'buffer_layout')}


def perform(plan, repo, batch, resume):
    verify_frozen(plan)
    tmp = Path(plan['tmpdir'])
    tmp.mkdir(exist_ok=True)
    env = os.environ.copy()
    env['TMPDIR'] = str(tmp)
    env['PYTHONDONTWRITEBYTECODE'] = '1'
    stable, first_directory, profiles = {}, {}, {}

    def qualify(job):
        outputs = validate_output(plan, job)
        profile = {field: outputs['identity'][field] for field in PROFILE_FIELDS}
        require(job['variant'] not in profiles or profiles[job['variant']] == profile, 'Per-ABI report profile inventory changed')
        key = (job['variant'], job['scene'], job['seed'])
        signature = stable_signature(outputs)
        if key in stable:
            compare_exact_directories(first_directory[key], job['directory'])
            require(signature == stable[key], f'Within-ABI/scene/seed output instability: {job["id"]}')
        return outputs, profile, key, signature

    for job in plan['jobs']:
        directory = Path(job['directory'])
        result_path = directory / 'result.json'
        if directory.exists():
            require(resume and result_path.is_file(), f'Existing/unknown job will not be retried: {directory}')
            result = read(result_path)
            require(result.get('status') == 'complete' and result.get('exit_code') == 0, f'Failed/unknown job will not be retried: {directory}')
            outputs, profile, key, signature = qualify(job)
            require(outputs == result['outputs'], f'Completed outputs changed: {directory}')
        else:
            verify_frozen(plan)
            directory.mkdir(parents=True)
            started = {'command': job['command'], 'cwd': str(repo), 'TMPDIR': str(tmp),
                       'binary_sha256': plan['binary']['sha256'],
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
                outputs, profile, key, signature = qualify(job)
                result = {'status': 'complete', 'exit_code': process.returncode, 'process_wall_seconds': elapsed,
                          'binary_sha256': started['binary_sha256'], 'repo_after': repo_state(repo), 'outputs': outputs}
            except Exception as error:
                write_new(result_path, {'status': 'failed_or_unknown', 'error': str(error),
                                       'process_wall_seconds': time.monotonic() - before, 'repo_after': repo_state(repo)})
                raise
            write_new(result_path, result)
        profiles[job['variant']] = profile
        first_directory.setdefault(key, directory)
        stable[key] = signature
        print(f'{job["id"]}: validated {result["process_wall_seconds"]:.3f}s process wall', flush=True)
    verify_frozen(plan)
    print('All 30 jobs complete. Run analyze for qualified host timings, resource metadata and exact output-equivalence evidence.', flush=True)


def distribution(values):
    return {'n': len(values), 'values': values, 'min': min(values), 'p50': statistics.median(values), 'range': [min(values), max(values)],
            'max': max(values), 'mean': statistics.mean(values), 'stdev': statistics.stdev(values) if len(values) > 1 else None}


def analyze(plan, repo, batch):
    verify_frozen(plan)
    require(not (batch / 'analysis.json').exists(), 'analysis.json exists; no overwrite')
    results, groups, profiles = {}, {}, {}
    for job in plan['jobs']:
        result = read(Path(job['directory']) / 'result.json')
        require(result.get('status') == 'complete' and result.get('exit_code') == 0, f'Incomplete job: {job["id"]}')
        outputs = validate_output(plan, job)
        require(outputs == result['outputs'], f'Outputs changed since validation: {job["id"]}')
        require(result['binary_sha256'] == plan['binary']['sha256'], 'Wrong binary identity')
        profile = {field: outputs['identity'][field] for field in PROFILE_FIELDS}
        require(job['variant'] not in profiles or profiles[job['variant']] == profile, 'Per-ABI report profile inventory changed')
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
        old, new = groups[(scene, 'compact4')], groups[(scene, 'extended8')]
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
        ratios = {field: timings['compact4'][field]['p50'] / timings['extended8'][field]['p50']
                  if timings['extended8'][field]['p50'] > 0 else None for field in timings['compact4']}
        scenes[scene] = {'timings': timings, 'compact4_over_extended8_p50_ratio': ratios,
                         'retained_cpu_delta_bytes': distribution([pair['resources']['observed_retained_cpu_delta_bytes'] for pair in pairs]),
                         'additional_scene_buffers': 4, 'additional_storage_buffers': 4,
                         'empty_light_minimum_bytes_contract': EMPTY_LIGHT_MINIMUM_BYTES,
                         'buffer_descriptor_delta_bytes': distribution([pair['resources']['observed_buffer_descriptor_delta_bytes'] for pair in pairs]),
                         'empty_minimum_padding_delta_bytes': distribution([pair['resources']['observed_empty_minimum_padding_delta_bytes'] for pair in pairs]),
                         'empty_light_minimum_observed_in_extended8_runs': sum(pair['resources']['scene_buffers_second']['empty_light_minimum_observed'] for pair in pairs),
                         'buffer_descriptor_bytes_reported': True, 'driver_memory_bytes_measured': False, 'memory_compression_claim': False,
                         'geometry_by_variant': {variant: results[groups[(scene, variant)][0]['id']]['outputs']['geometry'] for variant in VARIANTS},
                         'buffer_layout_by_variant': {variant: results[groups[(scene, variant)][0]['id']]['outputs']['buffer_layout'] for variant in VARIANTS},
                         'exact_png_and_four_npy_bytes_across_all_repeats_and_variants': True}
    verify_frozen(plan)
    write_new(batch / 'analysis.json', {
        'schema': 'cell-rt4g-abi-analysis-v1', 'plan_sha256': sha(batch / 'plan.json'),
        'repo_at_analysis': repo_state(repo), 'binary': plan['binary'], 'actual_report_profile_inventory': profiles,
        'within_variant_comparisons': within, 'across_variant_comparisons': across, 'scenes': scenes,
        'kernel_scope': {'trace_sha': 'Required different: explicit compact4/extended8 accessors are versioned.',
                         'resolve_sha': 'Required identical.',
                         'source_and_parameters': 'All source receipts, camera selection and frozen parameters must match.',
                         'prepared_identity': 'Required identical: both ABIs consume one canonical Prepared payload/profile/digest.',
                         'limitation': 'The runner inventories compiled identities and enforces finite output equality; it cannot prove by SHA alone that every trace-source change is layout-only.'},
        'limitations': [
            'Extended8 adds four scene/storage resources. CPU retained/payload bytes must match. Reported Buffer::size() descriptor delta must equal empty-buffer minimum padding delta. These are logical allocation sizes, not driver memory/RSS.',
            'Cross-layout recipe files are not required to match byte-for-byte. Every field except renderer profile/trace hash must agree across layouts.',
            'Any PNG/four-NPY byte difference is recorded numerically and then fails; no tolerance silently accepts drift.',
            'All timings are existing host-wall stages, not pure BVH/traversal, GPU timestamps, CPU utilization or completed upload time.',
            'Warm source paths and fresh alternating processes do not control OS/driver cache, thermal state or concurrent system work; five repeats are descriptive.',
            'Repository state is recorded only; frozen binary/input bytes and actual report identities qualify the executed comparison.',
        ],
    })
    print(f'Wrote {batch / "analysis.json"}')
    print(json.dumps({scene: {'p50_ratios': row['compact4_over_extended8_p50_ratio'],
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
        require(plan['schema'] == 'cell-rt4g-abi-plan-v1' and plan['repo'] == str(repo) and plan['mode'] == 'performance' and plan['batch'] == str(batch), 'Batch/repository/mode mismatch')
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
