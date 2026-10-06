#!/usr/bin/env python3
"""Read M23 raw captures, validate layouts, and emit compact descriptive JSON.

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
    return beauty, {'alpha_mean': float(alpha.mean()), 'alpha_sum': float(alpha.sum()),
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


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('batch', type=Path, help='fresh batch directory produced by run-quality.py')
    parser.add_argument('--output', type=Path, help='default: BATCH/quality-measurements.json')
    args = parser.parse_args()
    batch = args.batch.resolve(strict=True)
    manifest = json.loads((batch / 'manifest.json').read_text())
    if manifest.get('schema') != 'cell-m23-quality-run-v1':
        raise SystemExit('Unknown run manifest schema')
    shape = (manifest['height'], manifest['width'])
    valid = {}
    validations = []
    failures = []
    for case in manifest['cases']:
        label = {k: case[k] for k in ('fixture', 'algorithm', 'role', 'spp', 'seed')}
        if case['status'] != 'ok':
            failures.append({**label, 'status': case['status'], 'returncode': case['returncode'], 'folder': case['folder']})
            continue
        try:
            image, channels = load_capture(batch, case, shape)
            key = (case['fixture'], case['algorithm'], case['spp'], case['seed'])
            if key in valid:
                raise ValueError('duplicate case key')
            valid[key] = (image, case)
            validations.append({**label, **channels})
        except (OSError, ValueError, KeyError) as exc:
            failures.append({**label, 'status': 'capture_validation_failed', 'error': str(exc), 'folder': case['folder']})
    report = {'schema': 'cell-m23-quality-measurements-v1', 'batch': str(batch),
              'definition': {
                  'values': 'raw little-endian float32, linear HDR coverage-weighted RGB and alpha',
                  'foreground': 'fixed union of alpha>=0.5 masks from both algorithm-specific 1024SPP seed701 references',
                  'common_reference': 'arithmetic mean of baseline and candidate 1024SPP seed701 linear captures',
                  'sem': 'sample SD of per-seed statistic divided by sqrt(n); ddof=1; no pixel independence assumption',
                  'variance': 'sample variance across seeds at each pixel/channel, then averaged over region',
                  'mse': 'RGB squared error in linear raw units; per-seed summaries and ensemble-mean error',
                  'caveat': 'Finite noisy references and a pooled common reference are not ground truth. No physical unbiasedness claim. Same seed across different algorithms is not identical random-path sampling.',
                  'evidence_selection': 'predeclared: each fixture, each algorithm, 64SPP seed81; original native PNG bytes only'},
              'run_status_counts': manifest.get('status_counts', {}), 'failures': failures,
              'capture_validation_count': len(valid), 'fixtures': {}, 'evidence_pngs': [],
              'source_unchanged_run_report': manifest.get('sources_unchanged'),
              'binaries_unchanged_run_report': manifest.get('binaries_unchanged'),
              'fixed_recipe_byte_replay': 'not performed by these scripts; root performs separately'}
    for fixture in manifest['fixture_arguments']:
        refs = {a: valid.get((fixture, a, manifest['reference_spp'], manifest['reference_seed']))
                for a in ('baseline', 'candidate')}
        both = all(v is not None for v in refs.values())
        common = (refs['baseline'][0] + refs['candidate'][0]) * 0.5 if both else None
        mask = ((refs['baseline'][0][..., 3] >= 0.5) | (refs['candidate'][0][..., 3] >= 0.5)) if both else None
        detail = {'references_available': {a: v is not None for a, v in refs.items()},
                  'fixed_foreground_pixels': int(mask.sum()) if mask is not None else None,
                  'groups': [], 'paired_seed_mean_luminance_differences_candidate_minus_baseline': []}
        if both:
            b, c = refs['baseline'][0], refs['candidate'][0]
            detail['reference_difference'] = {
                'full_rgb_mse': float(((b[..., :3] - c[..., :3]) ** 2).mean()),
                'foreground_rgb_mse': float(((b[..., :3][mask] - c[..., :3][mask]) ** 2).mean()) if mask.any() else None,
                'alpha_mae': float(np.abs(b[..., 3] - c[..., 3]).mean()),
                'baseline_mean_luminance': float((b[..., :3] @ WEIGHTS).mean()),
                'candidate_mean_luminance': float((c[..., :3] @ WEIGHTS).mean())}
        for spp in manifest['sample_spps']:
            for algorithm in ('baseline', 'candidate'):
                samples = [(seed, valid[(fixture, algorithm, spp, seed)]) for seed in manifest['sample_seeds']
                           if (fixture, algorithm, spp, seed) in valid]
                if not samples:
                    detail['groups'].append({'algorithm': algorithm, 'spp': spp, 'n': 0, 'complete_8_seeds': False})
                    continue
                images = np.stack([v[0] for _, v in samples])
                own = refs[algorithm][0] if refs[algorithm] is not None else None
                detail['groups'].append({'algorithm': algorithm, 'spp': spp, 'n': len(samples),
                    'seeds': [s for s, _ in samples], 'complete_8_seeds': len(samples) == 8,
                    'full': region_stats(images, None, own, common),
                    'foreground': region_stats(images, mask, own, common) if mask is not None else None,
                    'mean_alpha': summary(images[..., 3].mean(axis=(1, 2))),
                    'elapsed_wall_seconds': summary([v[1]['elapsed_wall_seconds'] for _, v in samples])})
            paired = [s for s in manifest['sample_seeds'] if all((fixture, a, spp, s) in valid for a in ('baseline', 'candidate'))]
            if paired:
                entry = {'spp': spp, 'seeds': paired}
                for name, region in [('full', None), ('foreground', mask)]:
                    if name == 'foreground' and (region is None or not region.any()):
                        entry[name] = None
                        continue
                    differences = []
                    for seed in paired:
                        delta = (valid[(fixture, 'candidate', spp, seed)][0][..., :3]
                                 - valid[(fixture, 'baseline', spp, seed)][0][..., :3]) @ WEIGHTS
                        differences.append(float(delta.mean() if region is None else delta[region].mean()))
                    entry[name] = summary(differences)
                detail['paired_seed_mean_luminance_differences_candidate_minus_baseline'].append(entry)
        report['fixtures'][fixture] = detail
        for algorithm in ('baseline', 'candidate'):
            chosen = valid.get((fixture, algorithm, 64, 81))
            if chosen:
                file = batch / chosen[1]['folder'] / 'image.png'
                report['evidence_pngs'].append({'fixture': fixture, 'algorithm': algorithm, 'spp': 64, 'seed': 81,
                    'path': str(file), 'sha256': digest(file), 'bytes': file.stat().st_size, 'edited': False})
    report['channel_validation'] = validations
    report['complete'] = (manifest.get('finished') is True and not failures
                          and len(valid) == manifest['expected_case_count']
                          and manifest.get('sources_unchanged') is True
                          and manifest.get('binaries_unchanged') is True)
    output = args.output or batch / 'quality-measurements.json'
    output.write_text(json.dumps(report, ensure_ascii=False, indent=2, allow_nan=False) + '\n')
    print(json.dumps({'report': str(output), 'complete': report['complete'], 'validated_captures': len(valid),
                      'failures': len(failures), 'budget_rejected': sum(c['status'] == 'budget_rejected' for c in failures),
                      'native_evidence_pngs': len(report['evidence_pngs'])}, ensure_ascii=False))
    return 0 if report['complete'] else 2


if __name__ == '__main__':
    raise SystemExit(main())
