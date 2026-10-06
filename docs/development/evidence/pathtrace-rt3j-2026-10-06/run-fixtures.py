import hashlib,json,subprocess,time
from pathlib import Path
q=Path(__file__).resolve().parent;root=q.parents[2]
old=q/'headless-before';new=Path('/Volumes/App/Cell-RT3e-QA/cargo-target/debug/headless');runs=[]
sha=lambda p:hashlib.sha256(p.read_bytes()).hexdigest()
for fixture in ['opaque-endpoint','cutout']:
 for mode,bin in [('before',old),('mip',new),('base',new)]:
  name=fixture+'-'+mode;prefix=q/name
  cmd=[str(bin),'--glb',str(q/(fixture+'.glb')),'--camera','1','--texture-edge','0','--hdr',str(q/'black.hdr'),'--size','128','--spp','64','--seed','17','--bounces','1','--lighting','none','--background','transparent','--display-profile','linear-clamp-srgb-v1','--denoise','false','--out',str(prefix.with_suffix('.png')),'--capture-npy',str(prefix),'--write-recipe',str(prefix.with_suffix('.json'))]
  if mode!='before':cmd+=['--mask-filter','primary-base-material-v1' if mode=='base' else 'mip-threshold-v1']
  started=time.monotonic();before=sha(bin)
  with prefix.with_suffix('.log').open('wb') as f:r=subprocess.run(cmd,cwd=root,stdout=f,stderr=subprocess.STDOUT)
  record={'name':name,'command':cmd,'binary_sha256':before,'unchanged':before==sha(bin),'exit':r.returncode,'wall_seconds':time.monotonic()-started};runs.append(record);(q/'fixture-runs.json').write_text(json.dumps(runs,indent=2)+'\n');print(name,r.returncode,flush=True)
  if r.returncode:raise SystemExit(r.returncode)
