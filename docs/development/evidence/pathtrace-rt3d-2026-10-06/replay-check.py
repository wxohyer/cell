import subprocess,pathlib,json,hashlib,time
base=pathlib.Path('/private/tmp/cell-raytrace-ca75-captures-20261006/rt3d-quality-camera-final');base.mkdir(parents=True,exist_ok=True)
binary='/private/tmp/cell-raytrace-rt2e-check-target/debug/headless'
source=pathlib.Path('/private/tmp/cell-raytrace-rt3d-source-camera.glb')
records=[]
original=hashlib.sha256(source.read_bytes()).hexdigest()
def run(args):
 start=time.time();r=subprocess.run([binary]+args,capture_output=True,text=True,timeout=160)
 rec={'command':[binary]+args,'exit_code':r.returncode,'elapsed_s':time.time()-start,'stdout':r.stdout,'stderr':r.stderr};records.append(rec)
 return rec
for edge in [512,1024,2048,0]:
 d=base/str(edge);d.mkdir(exist_ok=True)
 r=run(['--glb',str(source),'--texture-edge',str(edge),'--source-scene','0','--camera','1','--lighting','light-box','--background','transparent','--stage','none','--size','128','--spp','16','--seed','41','--out',str(d/'first.png'),'--write-recipe',str(d/'recipe.json'),'--capture-npy',str(d/'raw')])
 if r['exit_code']!=0: continue
 r=run(['--recipe',str(d/'recipe.json'),'--out',str(d/'replayed.png'),'--capture-npy',str(d/'replayed-raw'),'--write-recipe',str(d/'reexport.json')])
 if r['exit_code']==0:
  r['png_equal']=(d/'first.png').read_bytes()==(d/'replayed.png').read_bytes()
  r['canonical_recipe_equal']=json.loads((d/'recipe.json').read_text())==json.loads((d/'reexport.json').read_text())
  r['raw_equal']={p.name:p.read_bytes()==(d/'replayed-raw'/p.name).read_bytes() for p in (d/'raw').glob('*.npy')}
  r['quality']=json.loads((d/'recipe.json').read_text())['model']['texture_edge']
# Strict old preparation profile and invalid qualities reject before writing PNG.
r=run(['--recipe','/private/tmp/cell-raytrace-ca75-captures-20261006/rt3c-recipe/recipe.json','--out',str(base/'old-rejected.png')]);r['no_png']=not (base/'old-rejected.png').exists()
for edge in ['768','4096']:
 r=run(['--glb',str(source),'--texture-edge',edge,'--out',str(base/f'invalid-{edge}.png')]);r['no_png']=not (base/f'invalid-{edge}.png').exists()
result={'source_before_sha256':original,'source_after_sha256':hashlib.sha256(source.read_bytes()).hexdigest(),'runs':records}
(base/'results.json').write_text(json.dumps(result,ensure_ascii=False,indent=2))
print(json.dumps([{k:v for k,v in r.items() if k not in ['stdout','stderr','command']} for r in records],indent=2))
for r in records:
 if r['exit_code']!=0: print(r['stderr'][-1000:])
