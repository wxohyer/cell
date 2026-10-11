#!/usr/bin/env python3
"""Compare fixed linear captures; retain the pre-existing GPU numeric gates.

This deliberately checks the coefficient-matched homogeneous volume model,
not Principled SSS. It imports no Cell or Blender implementation source.
"""
import argparse, hashlib, json, math, struct
from pathlib import Path

CASES = ('white', 'absorb', 'scatter', 'forward', 'backward', 'mixed')
ABIS = ('Compact4', 'Extended8')


def capture(path):
    raw = path.read_bytes()
    assert len(raw) == 16 * 16 * 4 * 4, (path, len(raw))
    values = struct.unpack('<1024f', raw)
    assert all(math.isfinite(v) and v >= 0 for v in values), path
    return [sum(values[c::4]) / 256 for c in range(3)], hashlib.sha256(raw).hexdigest()


def compare(cell, cycles, output):
    assert not output.exists(), 'Fresh comparison output required'
    metadata = json.loads((cycles / 'reference.json').read_text())
    assert metadata['threads'] == 2 and metadata['samples'] == 4096
    assert metadata['max_bounces'] == 32 and metadata['volume_bounces'] == 32
    assert metadata['denoise'] is False
    assert metadata['camera'] == {'ortho_scale': .25, 'position': [0, 0, 4]}
    assert metadata['geometry'] == {'cube_side': 2}
    rows = []
    for abi in ABIS:
        assert (cell / abi / 'scopes.txt').read_text() == '(None, None, None); uncaptured=[]'
        for case in CASES:
            a, cell_hash = capture(cell / abi / (case + '.rgba32le'))
            b, cycles_hash = capture(cycles / (case + '.rgba32le'))
            diagnostics = (cell / abi / (case + '-diagnostics.txt')).read_text()
            assert 'invalid=0 completed_spp=256 sample_min=Some(256) sample_max=Some(256)' in diagnostics
            errors = [abs(x - y) for x, y in zip(a, b)]
            gate = .015 if case == 'white' else .012
            assert all(v < gate for v in errors), (abi, case, errors, gate)
            rows.append(dict(abi=abi, case=case, cell=a, cycles=b,
                             absolute_error=errors, fixed_tolerance=gate,
                             cell_raw_sha256=cell_hash, cycles_raw_sha256=cycles_hash))
    report = dict(model=metadata['model'], cycles_metadata=metadata,
                  comparisons=len(rows), maximum_absolute_error=max(max(r['absolute_error']) for r in rows),
                  rows=rows)
    output.write_text(json.dumps(report, indent=2) + '\n')
    print(json.dumps({'comparisons': len(rows), 'maximum_absolute_error': report['maximum_absolute_error']}))


if __name__ == '__main__':
    parser = argparse.ArgumentParser()
    parser.add_argument('--cell-jobs', type=Path, required=True)
    parser.add_argument('--cycles', type=Path, required=True)
    parser.add_argument('--output', type=Path, required=True)
    args = parser.parse_args()
    compare(args.cell_jobs, args.cycles, args.output)
