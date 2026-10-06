from pathlib import Path
import subprocess, json, time, hashlib, re
root = Path('/private/tmp/cell-raytrace-ca75-captures-20261006/rt3c-primary-mips-quality')
root.mkdir()
binary = Path('/private/tmp/cell-raytrace-rt3c-headless')
base = ['--glb', 'arena/raytrace/target/asset-cache/nasa-cli.glb', '--hdr', '/Volumes/App/Github/3d-demo-data/hdri/aristea_wreck_puresky_1k.hdr', '--lighting', 'light-box', '--stage', 'none', '--background', 'transparent', '--size', '256', '--timeout', '120', '--denoise', 'true']
result = {'baseline': 'bc12cffe', 'scope': 'Current primary-mips binary, compared with retained bc12cffe algorithm results. OIDN2.5.1 CPU High, prefilter off. Process peak RSS includes loader/GPU/worker/SDK; not an SDK hard bound.', 'binary': {'path': str(binary), 'sha256': hashlib.sha256(binary.read_bytes()).hexdigest()}, 'runs': []}
for spp in [16, 64, 256]:
    for seed in range(81, 89):
        for mode in ['off']:
            label = f'{mode}-{spp}-{seed}'
            command = [str(binary)] + base + ['--spp', str(spp), '--seed', str(seed), '--denoise-prefilter', str(mode == 'on').lower(), '--out', str(root / (label+'.png')), '--capture-npy', str(root / (label+'-raw')), '--capture-filtered-npy', str(root / (label+'-filtered'))]
            started = time.perf_counter()
            proc = subprocess.run(['/usr/bin/time', '-l'] + command, capture_output=True, text=True)
            entry = {'label': label, 'mode': mode, 'spp': spp, 'seed': seed, 'command': command, 'exit_code': proc.returncode, 'wall_seconds': time.perf_counter()-started, 'stdout': proc.stdout, 'stderr': proc.stderr}
            rss = re.search(r'(\d+)\s+maximum resident set size', proc.stderr)
            if rss: entry['maximum_resident_set_size_bytes'] = int(rss.group(1))
            timings = re.search(r'auxiliary_passes=(\d+) auxiliary_seconds=([\d.]+) beauty_seconds=([\d.]+)', proc.stderr)
            if timings: entry['oidn'] = dict(zip(['auxiliary_passes', 'auxiliary_seconds', 'beauty_seconds'], [int(timings[1]), float(timings[2]), float(timings[3])]))
            if proc.returncode == 0: entry['png_sha256'] = hashlib.sha256((root / (label+'.png')).read_bytes()).hexdigest()
            result['runs'].append(entry)
            Path('/private/tmp/cell-raytrace-rt3c-quality-runs.json').write_text(json.dumps(result, indent=2, ensure_ascii=False)+'\n')
            print(label, proc.returncode, round(entry['wall_seconds'],3), entry.get('maximum_resident_set_size_bytes'), entry.get('oidn'), flush=True)
            if proc.returncode: raise RuntimeError(proc.stdout+proc.stderr)
