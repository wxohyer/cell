import subprocess,pathlib,json,time,hashlib
base=pathlib.Path('/private/tmp/cell-raytrace-ca75-captures-20261006/rt3d-rover');base.mkdir(parents=True,exist_ok=True)
binary='/private/tmp/cell-raytrace-rt2e-check-target/debug/headless';source=pathlib.Path('/Volumes/App/Github/3d-demo-data/models/nasa-m2020/Perseverance.glb')
sha=lambda:hashlib.sha256(source.read_bytes()).hexdigest()
before=sha();runs=[]
for edge in [512,1024,2048,0]:
 args=[binary,'--glb',str(source),'--texture-edge',str(edge),'--hdr','/Volumes/App/Github/3d-demo-data/hdri/aristea_wreck_puresky_1k.hdr','--lighting','light-box','--stage','none','--background','transparent','--size','256','--spp','64','--seed','81','--out',str(base/f'{edge}.png'),'--write-recipe',str(base/f'{edge}.json')]
 start=time.time();r=subprocess.run(args,capture_output=True,text=True,timeout=165)
 runs.append({'texture_edge':edge,'command':args,'exit_code':r.returncode,'elapsed_s':time.time()-start,'stdout':r.stdout,'stderr':r.stderr,'png_exists':(base/f'{edge}.png').exists()})
 print(edge,r.returncode,time.time()-start,r.stderr[-400:],flush=True)
(base/'results.json').write_text(json.dumps({'source_before_sha256':before,'source_after_sha256':sha(),'runs':runs},ensure_ascii=False,indent=2))
