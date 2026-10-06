#!/usr/bin/env python3
"""Generate strict custom-camera inputs only; never execute the renderer."""
import argparse
import copy
import math
import struct
from pathlib import Path
from qa_common import ROOT, destination, git_info, invariant, read, repo_path, require, save, sha, validate_renderer

parser = argparse.ArgumentParser(description=__doc__)
parser.add_argument('--repo', required=True, help='Explicit Cell checkout; no implicit cwd')
parser.add_argument('--source', type=Path, default=ROOT.parent / 'rt3l/smooth-common-64.json')
args = parser.parse_args()
repo = repo_path(args.repo)
source = args.source.resolve()
base = read(source)
require(base['schema_id'] == 'cell.render_job_snapshot' and base['schema_version'] == 1, 'Unexpected strict snapshot schema')
require(base['model']['kind'] == 'glb' and base['environment']['kind'] == 'file', 'Expected frozen GLB and HDR source')
require(base['parameters']['output']['size'] == [128, 128], 'Source size must already be 128x128')
require(base['parameters']['camera']['projection'] == {'kind': 'perspective'}, 'Expected perspective camera')
require('"custom" =>' in (repo / 'arena/raytrace/src/snapshot.rs').read_text(), 'Custom camera selection not found in current schema')
validate_renderer(repo, base)
for field in ['model', 'environment']:
    record = base[field]
    path = Path(record['locator'])
    require(path.stat().st_size == record['source_bytes'] and sha(path) == record['source_sha256'], f'Frozen {field} source has changed')

origin = [struct.unpack('>d', bytes.fromhex(bits))[0] for bits in base['parameters']['camera']['origin_f64_bits']]
f32 = lambda value: struct.unpack('<f', struct.pack('<f', value))[0]
pivot = [0., 1.35, 0.]
radius = 6.5
save(destination('source-snapshot.json'), base)
poses, jobs = [], []
variants = [
    ('raw16', 16, 81, 'off', 'raw16', None, False),
    ('raw64-oidn64', 64, 81, 'oidn', 'raw64', 'oidn64', False),
    ('reference2048', 2048, 7001, 'off', 'reference2048', None, False),
    ('raw64-oidn64-prefilter', 64, 81, 'oidn_prefiltered', 'raw64-prefilter', 'oidn64-prefilter', True),
]
for yaw in range(-8, 9, 2):
    pose_id = f'yaw-{("m" if yaw < 0 else "p")}{abs(yaw):02d}'
    theta = math.radians(yaw)
    world_position = [pivot[0] + radius * math.sin(theta), pivot[1], pivot[2] + radius * math.cos(theta)]
    position = [f32(value - frame) for value, frame in zip(world_position, origin)]
    target = [f32(value - frame) for value, frame in zip(pivot, origin)]
    poses.append({'id': pose_id, 'yaw_degrees': yaw, 'requested_world_position': world_position,
                  'represented_world_position': [local + frame for local, frame in zip(position, origin)],
                  'requested_world_target': pivot, 'represented_world_target': [local + frame for local, frame in zip(target, origin)]})
    for variant, spp, seed, denoise, raw, filtered, optional in variants:
        snapshot = copy.deepcopy(base)
        snapshot['camera_selection'] = {'kind': 'custom'}
        snapshot['parameters']['camera'].update(position=position, target=target, up=[0., 1., 0.])
        snapshot['parameters']['output'].update(samples_per_pixel=spp, denoise=denoise)
        snapshot['parameters']['trace']['seed'] = seed
        require(invariant(snapshot) == invariant(base), 'Unexpected mutation outside the camera/SPP/seed/denoise request')
        recipe = f'inputs/{pose_id}-{variant}.json'
        save(destination(recipe), snapshot)
        jobs.append({'id': f'{pose_id}-{variant}', 'pose': pose_id, 'yaw_degrees': yaw,
                     'spp': spp, 'seed': seed, 'denoise': denoise, 'optional': optional,
                     'recipe': recipe, 'recipe_sha256': sha(destination(recipe)),
                     'raw_capture': f'captures/{pose_id}/{raw}',
                     'filtered_capture': f'captures/{pose_id}/{filtered}' if filtered else None,
                     'png': f'images/{pose_id}-{variant}.png', 'log': f'logs/{pose_id}-{variant}.log'})
plan = {'schema': 'cell-rt3m-camera-trajectory-plan-v1', 'repo': str(repo), 'generation_git': git_info(repo),
        'canonical_root': str(ROOT), 'source_snapshot': str(source), 'source_snapshot_sha256': sha(source),
        'preserved_source_snapshot': 'source-snapshot.json', 'renderer': base['renderer'],
        'base_prepared_input_sha256': base['base_prepared_input_sha256'],
        'camera_rule': {'selection': 'custom', 'pivot_world': pivot, 'radius': radius,
                        'coordinate_rule': 'local f32 = requested world f64 minus unchanged origin_f64_bits',
                        'yaw_rule': 'x=radius*sin(yaw); z=radius*cos(yaw); target=pivot; up=+Y'},
        'common_random_prefix': {'low_spp_seed': 81, 'reference_seed': 7001, 'sampling': base['parameters']['trace']['sampling'],
                                 'note': 'Same low-SPP seed/settings preserves the declared progressive prefix; this is not a cross-SPP guide equality claim.'},
        'cost': {'main_jobs': 27, 'main_sample_passes': 9 * (16 + 64 + 2048), 'optional_extra_jobs': 9,
                 'optional_extra_sample_passes': 9 * 64, 'pixels_per_pass': 128 * 128},
        'poses': poses, 'jobs': jobs}
save(destination('trajectory-plan.json'), plan)
print(f'Prepared {len(poses)} poses, 27 main jobs + 9 optional prefilter jobs at {ROOT}; no renderer invoked.')
