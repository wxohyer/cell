#!/usr/bin/env python3
import hashlib,json,os,subprocess,time
from pathlib import Path
ROOT=Path('/Volumes/App/worktrees/ca75/Cell'); QA=Path('/Volumes/App/Cell-RT3h-QA')
BIN=Path('/Volumes/App/Cell-RT3e-QA/cargo-target/debug/headless')
def sha(p):
 h=hashlib.sha256()
 with p.open('rb') as f:
  for b in iter(lambda:f.read(65536),b''):h.update(b)
 return h.hexdigest()
env=dict(os.environ,RAYTRACE_OIDN_LIBRARY=str(ROOT/'arena/raytrace/target/oidn/oidn-2.5.1.arm64.macos/lib/libOpenImageDenoise.dylib'))
runs=[]
base=[str(BIN),'--glb','/Volumes/App/Cell-RT3e-QA/dropmesh/shader-ball-common.glb','--hdr','/Volumes/App/Cell-RT3e-QA/dropmesh/black.hdr','--source-scene','0','--camera','7','--texture-edge','0','--size','512','--spp','260','--seed','81','--sampling','counter-hash-v1','--bounces','5','--stage','none','--lighting','none','--background','transparent']
for name,profile,denoise,replay in [('fitted','narkowicz-fit-srgb-v1',False,False),('linear','linear-clamp-srgb-v1',False,False),('linear-replay','linear-clamp-srgb-v1',False,True),('filtered','narkowicz-fit-srgb-v1',True,False)]:
 out=QA/name
 cmd=([str(BIN),'--recipe',str(QA/'linear-recipe.json')] if replay else base+['--display-profile',profile,'--denoise',str(denoise).lower()])+['--out',str(out.with_suffix('.png')),'--capture-npy',str(out), '--write-recipe',str(QA/(name+'-recipe.json'))]
 if denoise:cmd+=['--capture-filtered-npy',str(QA/'filtered-hdr')]
 before=sha(BIN);t=time.monotonic()
 with (QA/(name+'.log')).open('wb') as f:r=subprocess.run(cmd,cwd=ROOT,env=env,stdout=f,stderr=subprocess.STDOUT)
 record={'name':name,'command':cmd,'exit':r.returncode,'wall_seconds':time.monotonic()-t,'binary_sha256':before,'binary_unchanged':before==sha(BIN),'oidn_selected_library':env['RAYTRACE_OIDN_LIBRARY'] if denoise else None}
 runs.append(record);(QA/'common-runs.json').write_text(json.dumps(runs,indent=2)+'\n')
 print(name,r.returncode,round(record['wall_seconds'],2),flush=True)
 if r.returncode:raise SystemExit(r.returncode)
