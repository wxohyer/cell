from pathlib import Path
import hashlib,json,shutil,subprocess,time
import numpy as np
q=Path('/Volumes/App/codex/Cell-raytrace-qa/rt3l');root=Path('/Volumes/App/worktrees/ca75/Cell')
binary=q/'headless-final';shutil.copy2('/Volumes/App/codex/Cell-RT3e-QA/cargo-target/debug/headless',binary)
sha=lambda p:hashlib.sha256(p.read_bytes()).hexdigest();records=[]
def run(name,args):
 cmd=[str(binary),*args,'--out',str(q/(name+'.png')),'--capture-npy',str(q/name),'--write-recipe',str(q/(name+'.json'))]
 start=time.monotonic()
 with (q/(name+'.log')).open('wb') as log: result=subprocess.run(cmd,cwd=root,stdout=log,stderr=subprocess.STDOUT)
 records.append(dict(name=name,command=cmd,exit=result.returncode,wall_seconds=time.monotonic()-start,binary_sha256=sha(binary)))
 (q/'final-runs.json').write_text(json.dumps(records,indent=2)+'\n');assert result.returncode==0,name
run('smooth-common-64',['--glb','/Volumes/App/codex/Cell-RT3e-QA/dropmesh/shader-ball-common.glb','--hdr','/Volumes/App/codex/Cell-RT3e-QA/dropmesh/black.hdr',
 '--source-scene','0','--camera','7','--texture-edge','0','--size','128','--spp','64','--seed','81','--sampling','counter-hash-v1','--bounces','5',
 '--stage','none','--lighting','none','--background','transparent','--display-profile','linear-clamp-srgb-v1','--normal-filter','renormalize-v1',
 '--mask-filter','mip-threshold-v1','--denoise','false'])
run('smooth-common-replay',['--recipe',str(q/'smooth-common-64.json')])
for suffix in ['.png','.json']: assert (q/('smooth-common-64'+suffix)).read_bytes()==(q/('smooth-common-replay'+suffix)).read_bytes()
for p in (q/'smooth-common-64').glob('*.npy'): assert p.read_bytes()==(q/'smooth-common-replay'/p.name).read_bytes()
a=np.load(q/'smooth-common-64/beauty-rgba.npy');b=np.load(q/'before-64-81/beauty-rgba.npy')
assert np.array_equal(a[...,3],b[...,3])
for file in ['albedo-rgb.npy','normal-rgb.npy','samples.npy']: assert (q/'smooth-common-64'/file).read_bytes()==(q/'before-64-81'/file).read_bytes()
meta=json.loads((q/'smooth-common-64/metadata.json').read_text());assert all(sha(q/'smooth-common-64'/f['path'])==f['sha256'] for f in meta['files'])
result=dict(recipe_png_npy_strict_replay_equal=True,manifests_valid=True,alpha_guides_samples_equal_m29=True,
 hdr_max_absolute_difference_m29=float(np.abs(a-b).max()),hdr_mean_absolute_difference_m29=float(np.abs(a-b).mean()),binary_sha256=sha(binary))
(q/'final-observations.json').write_text(json.dumps(result,indent=2)+'\n');print(json.dumps(result,indent=2))
