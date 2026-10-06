from pathlib import Path
import subprocess,json,time,hashlib,re
root=Path('/private/tmp/cell-raytrace-ca75-captures-20261006/rt3c-timing');root.mkdir()
result={'scope':'Serialized cold processes after other rendering/builds completed. No NPY IO. Same asset/camera/lighting, denoise no aux. RSS is whole process, not managed CPU or SDK memory.', 'runs':[]}
for spp in [16,64,256]:
 for seed in range(81,85):
  for mode,binary in [('before','/private/tmp/cell-raytrace-rt3b-headless'),('after','/private/tmp/cell-raytrace-rt3c-headless')]:
   label=f'{mode}-{spp}-{seed}';out=root/(label+'.png')
   command=[binary,'--glb','arena/raytrace/target/asset-cache/nasa-cli.glb','--hdr','/Volumes/App/Github/3d-demo-data/hdri/aristea_wreck_puresky_1k.hdr','--lighting','light-box','--stage','none','--background','transparent','--size','256','--spp',str(spp),'--seed',str(seed),'--timeout','120','--denoise','true','--out',str(out)]
   started=time.perf_counter();r=subprocess.run(['/usr/bin/time','-l']+command,capture_output=True,text=True)
   entry={'label':label,'mode':mode,'spp':spp,'seed':seed,'command':command,'binary_sha256':hashlib.sha256(Path(binary).read_bytes()).hexdigest(),'exit_code':r.returncode,'wall_seconds':time.perf_counter()-started,'stdout':r.stdout,'stderr':r.stderr}
   rss=re.search(r'(\d+)\s+maximum resident set size',r.stderr)
   if rss:entry['rss_bytes']=int(rss[1])
   if r.returncode==0:
    entry['png_sha256']=hashlib.sha256(out.read_bytes()).hexdigest()
    olddir='rt3b-prefilter-quality' if mode=='before' else 'rt3c-primary-mips-quality'
    expected=root.parent/olddir/f'off-{spp}-{seed}.png'
    assert hashlib.sha256(expected.read_bytes()).hexdigest()==entry['png_sha256']
   result['runs'].append(entry);Path('/private/tmp/cell-raytrace-rt3c-timing.json').write_text(json.dumps(result,indent=2)+'\n')
   print(label,r.returncode,entry['wall_seconds'],entry.get('rss_bytes'),flush=True)
   if r.returncode:raise RuntimeError(r.stdout+r.stderr)
