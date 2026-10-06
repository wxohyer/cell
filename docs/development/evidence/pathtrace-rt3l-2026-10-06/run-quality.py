import hashlib, json, subprocess, time
from pathlib import Path

q=Path(__file__).resolve().parent;root=Path('/Volumes/App/worktrees/ca75/Cell')
sha=lambda p:hashlib.sha256(p.read_bytes()).hexdigest()
old=q/'headless-before';new=q/'headless-candidate';runs=[]
base=['--glb','/Volumes/App/codex/Cell-RT3e-QA/dropmesh/shader-ball-common.glb',
      '--hdr','/Volumes/App/codex/Cell-RT3e-QA/dropmesh/black.hdr','--source-scene','0','--camera','7',
      '--texture-edge','0','--size','128','--sampling','counter-hash-v1','--bounces','5',
      '--stage','none','--lighting','none','--background','transparent',
      '--display-profile','linear-clamp-srgb-v1','--normal-filter','renormalize-v1',
      '--mask-filter','mip-threshold-v1','--denoise','false']
for mode,binary in [('before',old),('candidate',new)]:
 for spp,seeds in [(4096,[7001]),(16,range(81,89)),(64,range(81,89))]:
  for seed in seeds:
   name=f'{mode}-{spp}-{seed}';prefix=q/name
   command=[str(binary),*base,'--spp',str(spp),'--seed',str(seed),'--out',str(prefix.with_suffix('.png')),
            '--write-recipe',str(prefix.with_suffix('.json')),'--capture-npy',str(prefix)]
   before=sha(binary);start=time.monotonic()
   with prefix.with_suffix('.log').open('wb') as log:
    result=subprocess.run(command,cwd=root,stdout=log,stderr=subprocess.STDOUT)
   runs.append(dict(name=name,command=command,binary_sha256=before,binary_unchanged=before==sha(binary),
                    exit=result.returncode,wall_seconds=time.monotonic()-start))
   (q/'quality-runs.json').write_text(json.dumps(runs,indent=2)+'\n')
   print(name,result.returncode,flush=True)
   assert result.returncode==0 and before==sha(binary),name
