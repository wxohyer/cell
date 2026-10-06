#!/usr/bin/env python3
"""Read M25 raw captures, validate layouts, and emit compact descriptive JSON.

Requires numpy. Bundled Python is available at:
/Users/wcr/.cache/codex-runtimes/codex-primary-runtime/dependencies/python/bin/python3
No rendering, image editing, or ground-truth/bias claims are performed here.
"""
import argparse
import hashlib
import json
from pathlib import Path
import numpy as np

WEIGHTS = np.array([0.2126, 0.7152, 0.0722], dtype=np.float64)


def digest(path):
    h = hashlib.sha256()
    with path.open('rb') as f:
        for block in iter(lambda: f.read(1024 * 1024), b''):
            h.update(block)
    return h.hexdigest()


def summary(values):
    a = np.asarray(values, dtype=np.float64)
    if len(a) == 0:
        return {'n': 0, 'mean': None, 'sample_sd': None, 'sem': None}
    sd = a.std(axis=0, ddof=1) if len(a) > 1 else None
    convert = lambda v: None if v is None else np.asarray(v).tolist()
    return {'n': len(a), 'mean': convert(a.mean(axis=0)), 'sample_sd': convert(sd),
            'sem': convert(None if sd is None else sd / np.sqrt(len(a)))}


def load_capture(batch, case, shape):
    folder = (batch / case['folder']).resolve()
    if not folder.is_relative_to(batch):
        raise ValueError('case folder escapes batch')
    loaded = {}
    layouts = {}
    for name, channels in [('beauty-rgba.npy', 4), ('albedo-rgb.npy', 3), ('normal-rgb.npy', 3)]:
        relative = 'capture/' + name
        file = folder / relative
        record = case['artifacts'].get(relative)
        if record is None or digest(file) != record['sha256']:
            raise ValueError(f'{name}: missing artifact or SHA-256 mismatch')
        v = np.load(file, allow_pickle=False)
        if v.dtype.str != '<f4' or v.shape != (*shape, channels) or not v.flags.c_contiguous:
            raise ValueError(f'{name}: expected little-endian C-order float32 {(*shape, channels)}, got {v.dtype}/{v.shape}')
        if not np.isfinite(v).all():
            raise ValueError(f'{name}: nonfinite value')
        layouts[name] = {'shape': list(v.shape), 'dtype': v.dtype.str,
                         'c_contiguous': bool(v.flags.c_contiguous)}
        loaded[name] = v.astype(np.float64)
    beauty, albedo, normal = (loaded[n] for n in ('beauty-rgba.npy', 'albedo-rgb.npy', 'normal-rgb.npy'))
    alpha = beauty[..., 3]
    eps = 2e-5
    if beauty[..., :3].min() < -eps or alpha.min() < -eps or alpha.max() > 1 + eps:
        raise ValueError('beauty radiance/coverage outside expected ranges')
    if albedo.min() < -eps or np.any(albedo > alpha[..., None] + eps):
        raise ValueError('albedo is not a bounded coverage-weighted primary mean')
    if np.any(np.linalg.norm(normal, axis=-1) > alpha + eps):
        raise ValueError('normal mean magnitude exceeds camera coverage')
    if np.any(np.abs(beauty[..., :3][alpha == 0]) > eps):
        raise ValueError('transparent zero-coverage pixel contains nonzero radiance')
    if (folder / 'capture/shadow-catcher-udc.npy').exists():
        raise ValueError('unexpected catcher AOV: fixture parameters were meant to disable catcher')
    png = folder / 'image.png'
    if digest(png) != case['artifacts']['image.png']['sha256']:
        raise ValueError('PNG SHA-256 mismatch')
    return beauty, {'channel_layouts': layouts, 'alpha_mean': float(alpha.mean()), 'alpha_sum': float(alpha.sum()),
                    'albedo_mean_rgb': albedo.mean(axis=(0, 1)).tolist(),
                    'normal_mean_xyz': normal.mean(axis=(0, 1)).tolist(),
                    'normal_length_max': float(np.linalg.norm(normal, axis=-1).max())}


def region_stats(images, mask, own, common):
    # Inputs are linear, coverage-weighted RGB; do not unpremultiply low alpha.
    rgb = images[..., :3]
    selected = rgb.reshape(len(rgb), -1, 3) if mask is None else rgb[:, mask, :]
    if selected.shape[1] == 0:
        return {'pixels': 0, 'error': 'empty fixed foreground mask'}
    mean_rgb = selected.mean(axis=1)
    mean_luma = mean_rgb @ WEIGHTS
    result = {'pixels': selected.shape[1], 'mean_rgb': summary(mean_rgb),
              'mean_luminance': summary(mean_luma), 'per_seed_mean_luminance': mean_luma.tolist(),
              'mean_pixelwise_rgb_sample_variance': float(selected.var(axis=0, ddof=1).mean()) if len(rgb) > 1 else None,
              'mean_pixelwise_luminance_sample_variance': float((selected @ WEIGHTS).var(axis=0, ddof=1).mean()) if len(rgb) > 1 else None}
    for label, ref in [('own_reference', own), ('common_reference', common)]:
        if ref is None:
            result[label] = None
            continue
        target = ref[..., :3].reshape(-1, 3) if mask is None else ref[..., :3][mask]
        mse = ((selected - target[None]) ** 2).mean(axis=(1, 2))
        result[label] = {'per_seed_rgb_mse': summary(mse),
                         'ensemble_mean_rgb_mse': float(((selected.mean(axis=0) - target) ** 2).mean())}
    return result


ALGORITHMS = ('dynamic', 'counter', 'sobol')
COMPARISONS = (('dynamic', 'counter'), ('counter', 'sobol'))


def ratio(after, before):
    return float(after / before) if before is not None and before > 0 and after is not None else None


def paired_region(before, after, mask, common):
    """Same seed labels pair replicates; they do not imply identical paths/jitter."""
    b = before[..., :3].reshape(len(before), -1, 3) if mask is None else before[..., :3][:, mask, :]
    a = after[..., :3].reshape(len(after), -1, 3) if mask is None else after[..., :3][:, mask, :]
    if not b.shape[1]:
        return {'pixels': 0, 'error': 'empty fixed foreground mask'}
    b_luma = b.mean(axis=1) @ WEIGHTS
    a_luma = a.mean(axis=1) @ WEIGHTS
    bv = float(b.var(axis=0, ddof=1).mean()) if len(b) > 1 else None
    av = float(a.var(axis=0, ddof=1).mean()) if len(a) > 1 else None
    out = {
        'pixels': b.shape[1],
        'mean_luminance_before': summary(b_luma),
        'mean_luminance_after': summary(a_luma),
        'paired_mean_luminance_delta_after_minus_before': summary(a_luma - b_luma),
        'mean_pixelwise_rgb_variance_before': bv,
        'mean_pixelwise_rgb_variance_after': av,
        'pixelwise_rgb_variance_ratio_after_over_before': ratio(av, bv),
    }
    if common is not None:
        ref = common[..., :3].reshape(-1, 3) if mask is None else common[..., :3][mask]
        bm = ((b - ref[None]) ** 2).mean(axis=(1, 2))
        am = ((a - ref[None]) ** 2).mean(axis=(1, 2))
        out['common_reference'] = {
            'mse_before': summary(bm),
            'mse_after': summary(am),
            'paired_mse_delta_after_minus_before': summary(am - bm),
            'mse_ratio_after_over_before': ratio(float(am.mean()), float(bm.mean())),
        }
    else:
        out['common_reference'] = None
    return out


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('batch', type=Path, help='fresh M25 batch directory from run-quality.py')
    parser.add_argument('--output', type=Path, help='default: BATCH/quality-measurements.json')
    args = parser.parse_args()
    batch = args.batch.resolve(strict=True)
    manifest = json.loads((batch / 'manifest.json').read_text())
    if manifest.get('schema') != 'cell-m25-quality-run-v1':
        raise SystemExit('Unknown M25 manifest schema')
    if set(manifest['binaries']) != set(ALGORITHMS):
        raise SystemExit('Manifest must identify dynamic, counter and sobol binaries')
    shape = (manifest['height'], manifest['width'])
    if shape != (128, 128) or manifest['sample_spps'] != [16, 64, 256] or manifest['sample_seeds'] != list(range(81, 89)):
        raise SystemExit('Manifest does not describe the approved 128-square / 3 SPP / 8 seed protocol')
    if manifest['reference_spp'] != 1024 or manifest['reference_seed'] != 701:
        raise SystemExit('Unexpected reference protocol')
    valid, validations, failures = {}, [], []
    expected_keys = {
        (fixture, algorithm, spp, seed)
        for fixture in manifest['fixture_arguments']
        for algorithm in ALGORITHMS
        for spp, seeds in [(1024, [701])] + [(s, list(range(81, 89))) for s in [16, 64, 256]]
        for seed in seeds
    }
    for case in manifest['cases']:
        label = {k: case[k] for k in ('fixture', 'algorithm', 'role', 'spp', 'seed')}
        if case['status'] != 'ok':
            failures.append({**label, 'status': case['status'], 'returncode': case['returncode'], 'folder': case['folder']})
            continue
        try:
            key = (case['fixture'], case['algorithm'], case['spp'], case['seed'])
            if key not in expected_keys or key in valid:
                raise ValueError('unexpected or duplicate case key')
            if case['returncode'] != 0 or case.get('source_unchanged') is not True:
                raise ValueError('successful-case metadata disagrees with return code/source integrity')
            image, channels = load_capture(batch, case, shape)
            valid[key] = (image, case)
            validations.append({**label, **channels})
        except (OSError, ValueError, KeyError) as exc:
            failures.append({**label, 'status': 'capture_validation_failed', 'error': str(exc), 'folder': case['folder']})

    report = {
        'schema': 'cell-m25-quality-measurements-v1', 'batch': str(batch),
        'algorithms': {
            'dynamic': 'archived mutable-consumption sampler; no --sampling argument',
            'counter': 'fixed dimensions, --sampling counter-hash-v1',
            'sobol': 'fixed dimensions, --sampling sobol4-shuffled-scrambled-v1',
        },
        'definition': {
            'values': 'raw little-endian C-order float32, linear HDR coverage-weighted RGB and alpha',
            'foreground': 'fixed union of alpha>=0.5 masks from all three 1024SPP seed701 references',
            'common_reference': 'equal arithmetic mean of dynamic, counter and sobol 1024SPP seed701 captures',
            'sem': 'sample SD of per-seed statistic / sqrt(n), ddof=1; not a pixel-independence assumption',
            'variance': 'sample variance across seeds at each pixel/channel, then averaged over region',
            'mse': 'linear RGB squared error to each algorithm own finite reference or the three-reference mean',
            'comparisons': 'dynamic->counter isolates fixed addressing; counter->sobol isolates sampler strategy; code/build changes still require root review',
            'caveat': 'All references are finite noisy estimates, not physical ground truth. Neither MSE nor SEM proves physical unbiasedness. Same seed labels across algorithms do not mean the same rays, alpha coverage or sample paths.',
            'no_cross_profile_byte_requirement': True,
            'time': 'whole subprocess wall time including loading/CPU/GPU/readback, not GPU timestamp time',
            'evidence_selection': 'predeclared: both fixtures x three algorithms, 64SPP seed81; six original native PNGs, no resampling or editing',
        },
        'run_status_counts': manifest.get('status_counts', {}), 'failures': failures,
        'capture_validation_count': len(valid), 'fixtures': {}, 'evidence_pngs': [],
        'source_unchanged_run_report': manifest.get('sources_unchanged'),
        'binaries_unchanged_run_report': manifest.get('binaries_unchanged'),
        'fixed_recipe_byte_replay': 'not performed by these scripts; root verifies separately',
    }
    for fixture in manifest['fixture_arguments']:
        refs = {a: valid.get((fixture, a, 1024, 701)) for a in ALGORITHMS}
        all_refs = all(v is not None for v in refs.values())
        common = np.mean(np.stack([refs[a][0] for a in ALGORITHMS]), axis=0) if all_refs else None
        mask = np.logical_or.reduce([refs[a][0][..., 3] >= 0.5 for a in ALGORITHMS]) if all_refs else None
        detail = {
            'references_available': {a: v is not None for a, v in refs.items()},
            'fixed_foreground_pixels': int(mask.sum()) if mask is not None else None,
            'reference_means': {}, 'reference_pair_differences': [], 'groups': [],
            'comparisons': [],
        }
        for algorithm in ALGORITHMS:
            if refs[algorithm] is not None:
                ref = refs[algorithm][0]
                detail['reference_means'][algorithm] = {
                    'mean_luminance_full': float((ref[..., :3] @ WEIGHTS).mean()),
                    'mean_luminance_foreground': float((ref[..., :3][mask] @ WEIGHTS).mean()) if mask is not None and mask.any() else None,
                    'mean_alpha': float(ref[..., 3].mean()),
                }
        for before_name, after_name in COMPARISONS:
            if refs[before_name] is None or refs[after_name] is None:
                continue
            b, a = refs[before_name][0], refs[after_name][0]
            detail['reference_pair_differences'].append({
                'before': before_name, 'after': after_name,
                'full_rgb_mse_between_references': float(((a[..., :3] - b[..., :3]) ** 2).mean()),
                'foreground_rgb_mse_between_references': float(((a[..., :3][mask] - b[..., :3][mask]) ** 2).mean()) if mask is not None and mask.any() else None,
                'alpha_mae_between_references': float(np.abs(a[..., 3] - b[..., 3]).mean()),
            })
        for spp in manifest['sample_spps']:
            for algorithm in ALGORITHMS:
                samples = [(seed, valid[(fixture, algorithm, spp, seed)]) for seed in manifest['sample_seeds']
                           if (fixture, algorithm, spp, seed) in valid]
                if not samples:
                    detail['groups'].append({'algorithm': algorithm, 'spp': spp, 'n': 0, 'complete_8_seeds': False})
                    continue
                images = np.stack([v[0] for _, v in samples])
                own = refs[algorithm][0] if refs[algorithm] is not None else None
                detail['groups'].append({
                    'algorithm': algorithm, 'spp': spp, 'n': len(samples),
                    'seeds': [s for s, _ in samples], 'complete_8_seeds': len(samples) == 8,
                    'full': region_stats(images, None, own, common),
                    'foreground': region_stats(images, mask, own, common) if mask is not None else None,
                    'mean_alpha': summary(images[..., 3].mean(axis=(1, 2))),
                    'elapsed_wall_seconds': summary([v[1]['elapsed_wall_seconds'] for _, v in samples]),
                })
            for before_name, after_name in COMPARISONS:
                seeds = [s for s in manifest['sample_seeds'] if all((fixture, a, spp, s) in valid for a in (before_name, after_name))]
                comparison = {'before': before_name, 'after': after_name, 'spp': spp, 'seeds': seeds,
                              'paired_seed_count': len(seeds), 'complete_8_pairs': len(seeds) == 8}
                if seeds:
                    before = np.stack([valid[(fixture, before_name, spp, s)][0] for s in seeds])
                    after = np.stack([valid[(fixture, after_name, spp, s)][0] for s in seeds])
                    comparison['full'] = paired_region(before, after, None, common)
                    comparison['foreground'] = paired_region(before, after, mask, common) if mask is not None else None
                    comparison['paired_mean_alpha_delta_after_minus_before'] = summary(
                        (after[..., 3] - before[..., 3]).mean(axis=(1, 2)))
                detail['comparisons'].append(comparison)
        report['fixtures'][fixture] = detail
        for algorithm in ALGORITHMS:
            chosen = valid.get((fixture, algorithm, 64, 81))
            if chosen:
                file = batch / chosen[1]['folder'] / 'image.png'
                report['evidence_pngs'].append({
                    'fixture': fixture, 'algorithm': algorithm, 'spp': 64, 'seed': 81,
                    'path': str(file), 'sha256': digest(file), 'bytes': file.stat().st_size, 'edited': False,
                })
    report['channel_validation'] = validations
    report['missing_case_count'] = len(expected_keys - set(valid))
    report['complete'] = (
        manifest.get('finished') is True and not failures
        and set(valid) == expected_keys and len(expected_keys) == 150
        and manifest.get('sources_unchanged') is True
        and manifest.get('binaries_unchanged') is True
        and len(report['evidence_pngs']) == 6
    )
    output = args.output or batch / 'quality-measurements.json'
    output.write_text(json.dumps(report, ensure_ascii=False, indent=2, allow_nan=False) + '\n')
    print(json.dumps({
        'report': str(output), 'complete': report['complete'], 'validated_captures': len(valid),
        'failures': len(failures), 'missing_cases': report['missing_case_count'],
        'budget_rejected': sum(c['status'] == 'budget_rejected' for c in failures),
        'native_evidence_pngs': len(report['evidence_pngs']),
    }, ensure_ascii=False))
    return 0 if report['complete'] else 2


if __name__ == '__main__':
    raise SystemExit(main())
