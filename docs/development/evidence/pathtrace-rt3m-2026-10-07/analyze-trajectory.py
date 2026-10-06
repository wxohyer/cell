#!/usr/bin/env python3
"""Analyze same-camera HDR error and temporal differences of error residuals."""
import argparse
import numpy as np
from qa_common import ROOT, destination, git_info, read, repo_path, require, save, sha, validate_capture

parser = argparse.ArgumentParser(description=__doc__)
parser.add_argument('--repo', required=True, help='Explicit Cell checkout, recorded as analysis context')
parser.add_argument('--include-prefilter', action='store_true')
args = parser.parse_args()
repo = repo_path(args.repo)
plan_path = destination('trajectory-plan.json')
plan = read(plan_path)
journal = read(destination('trajectory-runs.json'))
require(plan['repo'] == str(repo) and journal['repo'] == str(repo), 'Explicit repository differs from trajectory provenance')
require(journal['plan_sha256'] == sha(plan_path), 'Run journal belongs to a different trajectory plan')
require(plan['canonical_root'] == str(ROOT), 'Noncanonical output root')
selected = [job for job in plan['jobs'] if args.include_prefilter or not job['optional']]
arrays = {}
capture_evidence = []


def load_capture(relative, job, filtered=False):
    metadata = validate_capture(relative, job, filtered)
    folder = destination(relative)
    result = {}
    for filename, key, shape, kind in [
        ('beauty-rgba.npy', 'beauty', (128, 128, 4), '<f4'),
        ('albedo-rgb.npy', 'albedo', (128, 128, 3), '<f4'),
        ('normal-rgb.npy', 'normal', (128, 128, 3), '<f4'),
        ('samples.npy', 'samples', (128, 128, 1), '<u4'),
    ]:
        value = np.load(folder / filename, allow_pickle=False)
        require(value.shape == shape and value.dtype == np.dtype(kind), f'Unexpected array layout: {folder / filename}')
        require(np.isfinite(value).all(), f'Nonfinite numeric capture: {folder / filename}')
        result[key] = value
    require((result['samples'] == job['spp']).all(), f'Per-pixel sample count mismatch: {folder}')
    alpha = result['beauty'][..., 3]
    require(((alpha >= 0.) & (alpha <= 1.)).all(), f'Coverage outside [0,1]: {folder}')
    require((result['beauty'][..., :3] >= 0.).all(), f'Negative HDR result: {folder}')
    capture_evidence.append({'path': relative, 'metadata_sha256': sha(folder / 'metadata.json'),
                             'kind': metadata['capture']['kind'], 'profile': metadata['capture']['profile'],
                             'actual_spp': metadata['actual_spp'], 'payload_hashes_verified': True})
    return result


def identical(a, b):
    # Byte comparison catches signed-zero and NaN representation differences;
    # finite checks already rejected NaN inputs independently.
    return a.shape == b.shape and a.dtype == b.dtype and a.tobytes() == b.tobytes()


def preservation(raw, filtered, label):
    flags = {name: identical(raw[name], filtered[name]) for name in ['albedo', 'normal', 'samples']}
    flags['coverage'] = identical(raw['beauty'][..., 3], filtered['beauty'][..., 3])
    require(all(flags.values()), f'OIDN changed raw guides/coverage/sample counts: {label}: {flags}')
    return flags


def rgb_stats(error, mask=None):
    values = error if mask is None else error[mask]
    if values.size == 0:
        return {'pixels': 0, 'mse': None, 'rmse': None, 'mean_signed_rgb': None}
    values = values.reshape(-1, 3)
    mse = float(np.mean(values * values, dtype=np.float64))
    return {'pixels': len(values), 'mse': mse, 'rmse': float(np.sqrt(mse)),
            'mean_signed_rgb': values.mean(axis=0, dtype=np.float64).tolist()}


def coverage_stats(error, mask=None):
    values = error if mask is None else error[mask]
    if values.size == 0:
        return {'pixels': 0, 'mse': None, 'mae': None, 'mean_signed': None}
    return {'pixels': int(values.size), 'mse': float(np.mean(values * values, dtype=np.float64)),
            'mae': float(np.mean(np.abs(values), dtype=np.float64)),
            'mean_signed': float(values.mean(dtype=np.float64))}


def gradient_stats(candidate, reference, opaque):
    pairs = []
    for axis in [0, 1]:
        a = np.diff(candidate[..., :3], axis=axis)
        b = np.diff(reference[..., :3], axis=axis)
        mask = (opaque[1:, :] & opaque[:-1, :]) if axis == 0 else (opaque[:, 1:] & opaque[:, :-1])
        if mask.any():
            pairs.append((a[mask], b[mask]))
    if not pairs:
        return {'opaque_neighbor_pairs': 0, 'gradient_error_mse': None, 'candidate_gradient_rms': None, 'reference_gradient_rms': None}
    a = np.concatenate([pair[0] for pair in pairs])
    b = np.concatenate([pair[1] for pair in pairs])
    return {'opaque_neighbor_pairs': len(a), 'gradient_error_mse': float(np.mean((a - b) ** 2)),
            'candidate_gradient_rms': float(np.sqrt(np.mean(a ** 2))),
            'reference_gradient_rms': float(np.sqrt(np.mean(b ** 2)))}


for job in selected:
    record = journal['jobs'].get(job['id'], {})
    require(record.get('status') == 'complete' and record.get('exit_code') == 0, f'Job not completed: {job["id"]}')
    require(sha(destination(job['recipe'])) == job['recipe_sha256'], f'Input changed: {job["recipe"]}')
    raw = load_capture(job['raw_capture'], job)
    arrays[job['raw_capture']] = raw
    if job['filtered_capture']:
        filtered = load_capture(job['filtered_capture'], job, filtered=True)
        preservation(raw, filtered, job['id'])
        arrays[job['filtered_capture']] = filtered

groups = ['raw16', 'raw64', 'oidn64'] + (['oidn64-prefilter'] if args.include_prefilter else [])
poses = []
residuals = {group: [] for group in groups}
references = []
for pose in plan['poses']:
    prefix = f'captures/{pose["id"]}/'
    reference = arrays[prefix + 'reference2048']['beauty'].astype(np.float64)
    references.append(reference)
    support = reference[..., 3] > 0.
    opaque = reference[..., 3] == 1.
    raw64 = arrays[prefix + 'raw64']
    row = {'pose': pose['id'], 'yaw_degrees': pose['yaw_degrees'],
           'world_position': pose['represented_world_position'],
           'reference_covered_pixels': int(support.sum()), 'reference_fully_covered_pixels': int(opaque.sum()),
           'oidn_preservation': preservation(raw64, arrays[prefix + 'oidn64'], pose['id']), 'groups': {}}
    if args.include_prefilter:
        pre_raw = arrays[prefix + 'raw64-prefilter']
        same_input = {name: identical(raw64[name], pre_raw[name]) for name in ['beauty', 'albedo', 'normal', 'samples']}
        require(all(same_input.values()), f'Optional prefilter run did not reproduce the same raw input: {pose["id"]}')
        row['prefilter_same_raw_input'] = same_input
        row['prefilter_preservation'] = preservation(pre_raw, arrays[prefix + 'oidn64-prefilter'], pose['id'])
    for group in groups:
        candidate = arrays[prefix + group]['beauty'].astype(np.float64)
        residual = candidate - reference
        residuals[group].append(residual)
        row['groups'][group] = {
            'linear_hdr_rgb_error': {'full_frame': rgb_stats(residual[..., :3]),
                                     'reference_support': rgb_stats(residual[..., :3], support),
                                     'reference_opaque': rgb_stats(residual[..., :3], opaque)},
            'coverage_error': coverage_stats(residual[..., 3]),
            'opaque_detail_gradient': gradient_stats(candidate, reference, opaque),
        }
    poses.append(row)

temporal = {}
summary = {}
for group in groups:
    transitions = []
    for index in range(1, len(poses)):
        # Remove each pose's own finite high-SPP image before differencing.
        # Raw I_i-I_(i-1) mixes real camera motion with sampling/filter error.
        delta = residuals[group][index] - residuals[group][index - 1]
        current, previous = references[index], references[index - 1]
        union = (current[..., 3] > 0.) | (previous[..., 3] > 0.)
        opaque = (current[..., 3] == 1.) & (previous[..., 3] == 1.)
        transitions.append({
            'from_yaw_degrees': poses[index - 1]['yaw_degrees'], 'to_yaw_degrees': poses[index]['yaw_degrees'],
            'residual_delta_rgb': {'full_frame': rgb_stats(delta[..., :3]),
                                   'reference_support_union': rgb_stats(delta[..., :3], union),
                                   'reference_opaque_intersection': rgb_stats(delta[..., :3], opaque)},
            'residual_delta_coverage': coverage_stats(delta[..., 3]),
        })
    temporal[group] = transitions
    summary[group] = {
        'mean_pose_full_frame_hdr_rgb_mse': float(np.mean([row['groups'][group]['linear_hdr_rgb_error']['full_frame']['mse'] for row in poses])),
        'mean_pose_full_frame_coverage_mse': float(np.mean([row['groups'][group]['coverage_error']['mse'] for row in poses])),
        'mean_transition_full_frame_residual_rgb_mse': float(np.mean([row['residual_delta_rgb']['full_frame']['mse'] for row in transitions])),
        'mean_transition_full_frame_residual_coverage_mse': float(np.mean([row['residual_delta_coverage']['mse'] for row in transitions])),
    }

observations = {
    'schema': 'cell-rt3m-camera-trajectory-observations-v1', 'repo': str(repo), 'analysis_git': git_info(repo),
    'plan_sha256': sha(plan_path), 'run_journal_sha256': sha(destination('trajectory-runs.json')),
    'binary_sha256': journal['binary_sha256'], 'oidn_library_sha256': journal['oidn_library_sha256'],
    'reference_note': 'Each pose uses its own 2048-SPP Raw seed-7001 image. This is a finite independent-seed estimate, not physical ground truth; its noise contributes to all reported spatial and temporal residuals. No reference variance or confidence interval is estimated from this one trajectory.',
    'signal_note': 'Linear HDR premultiplied RGB before EV/display/sRGB; coverage compared separately. No division by noisy alpha.',
    'temporal_definition': '(candidate_i-reference_i) - (candidate_(i-1)-reference_(i-1)) on the same screen grid; raw image frame difference is never reported as flicker.',
    'temporal_limit': 'A fixed screen-grid residual-change proxy, not motion-compensated perceptual flicker. Raw and OIDN are reported separately. Common random seeds across poses correlate errors; results are descriptive, not independent replicates.',
    'guide_note': 'Stored albedo/normal guides and sample counts must remain byte-identical between the Raw and OIDN capture of each 64-SPP run, including optional auxiliary-prefilter mode. Different SPP or camera poses are not expected to have identical guides.',
    'gradient_note': 'First differences on fully covered reference neighbor pairs provide a detail/noise diagnostic; reference gradients still contain finite-SPP noise, and lower candidate gradient RMS alone does not establish lost detail.',
    'numpy_version': np.__version__,
    'summary': summary, 'poses': poses, 'temporal_residuals': temporal, 'verified_captures': capture_evidence,
}
save(destination('trajectory-observations.json'), observations, replace=True)
print(__import__('json').dumps(summary, indent=2))
