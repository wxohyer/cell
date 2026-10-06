#!/usr/bin/env python3
import json,subprocess,time,hashlib
from pathlib import Path
q=Path('/Volumes/App/Cell-RT3i-QA');root=Path('/Volumes/App/worktrees/ca75/Cell');bin=Path('/Volumes/App/Cell-RT3e-QA/cargo-target/debug/headless');runs=[];import sys
case=sys.argv[1];out=q/('quality-'+case);out.mkdir(exist_ok=True)
profiles={'original':(case+'-mips.glb','renormalize-v1'),'filtered':(case+'-mips.glb','unit-mean-vmf-ggx-code-v1'),'point':(case+'-point.glb','renormalize-v1')}
sha=lambda p:hashlib.sha256(p.read_bytes()).hexdigest();binary=sha(bin)
def run(name,profile,spp,seed):
 model,normal=profiles[profile];prefix=out/name
 cmd=[str(bin),'--glb',str(q/model),'--hdr',str(q/'peaked.hdr'),'--camera','1','--texture-edge','0','--size','64','--spp',str(spp),'--seed',str(seed),'--sampling','counter-hash-v1','--bounces','2','--lighting','none','--background','transparent','--normal-filter',normal,'--denoise','false','--display-profile','linear-clamp-srgb-v1','--out',str(prefix.with_suffix('.png')),'--capture-npy',str(prefix),'--write-recipe',str(prefix.with_suffix('.json'))]
 assert sha(bin)==binary
 t=time.monotonic()
 with prefix.with_suffix('.log').open('wb') as f:r=subprocess.run(cmd,cwd=root,stdout=f,stderr=subprocess.STDOUT)
 row={'name':name,'profile':profile,'spp':spp,'seed':seed,'exit':r.returncode,'wall_seconds':time.monotonic()-t,'command':cmd,'binary_sha256':binary,'unchanged':sha(bin)==binary};runs.append(row);(q/('quality-'+case+'-runs.json')).write_text(json.dumps(runs,indent=2)+'\n');print(name,r.returncode,flush=True)
 if r.returncode:raise SystemExit(r.returncode)
for profile in profiles:run('reference-'+profile,profile,1024,701)
for spp in [16,64]:
 for i,seed in enumerate(range(81,89)):
  order=list(profiles);order=order[i%3:]+order[:i%3]
  for profile in order:run(f'{profile}-{spp}-{seed}',profile,spp,seed)
