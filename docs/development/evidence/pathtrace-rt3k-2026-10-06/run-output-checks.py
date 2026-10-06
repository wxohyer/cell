import hashlib, json, os, subprocess, time
from pathlib import Path
import numpy as np

q = Path(__file__).resolve().parent
root = q.parents[2]
binary = Path('/Volumes/App/Cell-RT3e-QA/cargo-target/debug/headless')
oidn = root/'arena/raytrace/target/oidn/oidn-2.5.1.arm64.macos/lib/libOpenImageDenoise.dylib'
assert oidn.is_file()
sha = lambda p: hashlib.sha256(p.read_bytes()).hexdigest()
runs = []
def run(name, args):
    cmd = [str(binary), *args, '--out', str(q/(name+'.png')), '--capture-npy', str(q/name),
           '--write-recipe', str(q/(name+'.json'))]
    env = dict(os.environ, RAYTRACE_OIDN_LIBRARY=str(oidn))
    start = time.monotonic()
    with (q/(name+'.log')).open('wb') as log:
        result = subprocess.run(cmd, cwd=root, env=env, stdout=log, stderr=subprocess.STDOUT)
    runs.append(dict(name=name, command=cmd, binary_sha256=sha(binary), exit=result.returncode,
                     oidn_requested_library=str(oidn), wall_seconds=time.monotonic()-start))
    (q/'output-runs.json').write_text(json.dumps(runs,indent=2)+'\n')
    assert result.returncode == 0, name

common = ['--glb','/Volumes/App/Cell-RT3e-QA/dropmesh/shader-ball-common.glb',
          '--hdr','/Volumes/App/Cell-RT3e-QA/dropmesh/black.hdr','--source-scene','0','--camera','7',
          '--texture-edge','0','--size','512','--spp','270','--seed','81','--sampling','counter-hash-v1',
          '--bounces','5','--stage','none','--lighting','none','--background','transparent',
          '--display-profile','linear-clamp-srgb-v1','--normal-filter','renormalize-v1',
          '--mask-filter','mip-threshold-v1']
run('common-raw', common+['--denoise','false'])
run('common-oidn', common+['--denoise','true','--capture-filtered-npy',str(q/'common-filtered')])
run('receiver', ['--scene','materials','--size','64','--spp','16','--seed','81','--stage','none',
                 '--lighting','studio','--background','transparent','--shadow-catcher','-1',
                 '--denoise','false'])
observations = {}
for name in ['common-raw','common-oidn','common-filtered','receiver']:
    meta=json.loads((q/name/'metadata.json').read_text())
    assert meta['schema_version'] == 2
    assert all(sha(q/name/f['path']) == f['sha256'] for f in meta['files'])
    observations[name] = dict(schema_version=2, payload_hashes_valid=True,
        receiver=meta['shadow_receiver'], actual_spp=meta['actual_spp'])
assert np.array_equal(np.load(q/'common-raw/beauty-rgba.npy'),np.load(q/'common-oidn/beauty-rgba.npy'))
for name, old in [('common-raw','linear-270'),('common-filtered','linear-270-filtered')]:
    previous=Path('/Volumes/App/Cell-RT3h-QA')/old/'beauty-rgba.npy'
    if previous.is_file():
        a=np.load(q/name/'beauty-rgba.npy'); b=np.load(previous)
        observations[name]['versus_m26'] = dict(max_abs=float(np.abs(a-b).max()),
            mean_abs=float(np.abs(a-b).mean()), alpha_identical=bool(np.array_equal(a[...,3],b[...,3])),
            identical=bool(np.array_equal(a,b)))
udc=np.load(q/'receiver/shadow-catcher-udc.npy')
observations['receiver']['udc_shape']=list(udc.shape)
observations['receiver']['udc_max']=udc.max(axis=(0,1)).tolist()
assert udc[...,0].max()>0 and udc[...,2].max()>0
(q/'output-observations.json').write_text(json.dumps(observations,indent=2)+'\n')
print('Common source comparison and schema-v2 receiver export passed.')
