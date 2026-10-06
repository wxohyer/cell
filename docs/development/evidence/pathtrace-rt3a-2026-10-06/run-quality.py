from pathlib import Path
import subprocess,json,time,hashlib
root=Path('/private/tmp/cell-raytrace-ca75-captures-20261006/rt3a-guide-quality');root.mkdir()
base=['--glb','arena/raytrace/target/asset-cache/nasa-cli.glb','--hdr','/Volumes/App/Github/3d-demo-data/hdri/aristea_wreck_puresky_1k.hdr','--lighting','light-box','--stage','none','--background','transparent','--size','256','--timeout','120']
result={'baseline':'aa32e9ec','scope':'Same original bytes, pose/default fit,256x256,light-box+HDR,box filter; guides only; self high-SPP reference for variance not energy bias','binaries':{k:{'path':f'/private/tmp/cell-raytrace-rt3a-{k}-headless','sha256':hashlib.sha256(Path(f'/private/tmp/cell-raytrace-rt3a-{k}-headless').read_bytes()).hexdigest()} for k in ['before','after']},'runs':[]}
manifest=Path('/private/tmp/cell-raytrace-rt3a-quality-runs.json')
def record(label,binary,spp,seed,denoise,capture=True):
 png=root/(label+'.png');linear=root/(label+'-linear');command=[binary]+base+['--spp',str(spp),'--seed',str(seed),'--denoise',str(denoise).lower(),'--out',str(png)]
 if capture:command+=['--capture-npy',str(linear)]
 started=time.perf_counter();p=subprocess.run(command,capture_output=True,text=True)
 entry={'label':label,'spp':spp,'seed':seed,'denoise':denoise,'command':command,'exit_code':p.returncode,'wall_seconds':time.perf_counter()-started,'stdout':p.stdout,'stderr':p.stderr}
 if p.returncode==0:entry['png_sha256']=hashlib.sha256(png.read_bytes()).hexdigest()
 result['runs'].append(entry);manifest.write_text(json.dumps(result,indent=2,ensure_ascii=False)+'\n')
 print(label,p.returncode,round(entry['wall_seconds'],3),flush=True)
 if p.returncode:raise RuntimeError(p.stderr)
record('reference-1024',result['binaries']['after']['path'],1024,701,False)
for spp in [16,64,256]:
 for seed in range(81,89):
  for version in ['before','after']:record(f'{version}-{spp}-{seed}',result['binaries'][version]['path'],spp,seed,True)
print('All quality renders complete',flush=True)
