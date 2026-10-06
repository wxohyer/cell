from pathlib import Path
import json,subprocess,hashlib
root=Path('/private/tmp/cell-raytrace-ca75-captures-20261006/rt3c-recipe');root.mkdir()
binary='/private/tmp/cell-raytrace-rt3c-headless'
result={'binary_sha256':hashlib.sha256(Path(binary).read_bytes()).hexdigest(),'runs':[]}
def run(name,args,expected):
 c=[binary]+args;r=subprocess.run(c,capture_output=True,text=True)
 result['runs'].append({'name':name,'command':c,'exit_code':r.returncode,'stdout':r.stdout,'stderr':r.stderr});assert r.returncode==expected
run('fresh',['--glb','arena/raytrace/target/asset-cache/nasa-cli.glb','--hdr','/Volumes/App/Github/3d-demo-data/hdri/aristea_wreck_puresky_1k.hdr','--stage','none','--lighting','light-box','--background','transparent','--size','64','--spp','16','--seed','41','--denoise','false','--out',str(root/'first.png'),'--write-recipe',str(root/'recipe.json'),'--capture-npy',str(root/'first-raw')],0)
run('replay',['--recipe',str(root/'recipe.json'),'--out',str(root/'second.png'),'--write-recipe',str(root/'reexport.json'),'--capture-npy',str(root/'second-raw')],0)
assert json.loads((root/'recipe.json').read_text())==json.loads((root/'reexport.json').read_text())
for file in ['beauty-rgba.npy','albedo-rgb.npy','normal-rgb.npy']:
 assert (root/'first-raw'/file).read_bytes()==(root/'second-raw'/file).read_bytes()
assert (root/'first.png').read_bytes()==(root/'second.png').read_bytes()
run('reject-actual-rt3b-recipe',['--recipe',str(root.parent/'rt3b-recipe/recipe.json'),'--out',str(root/'rejected.png')],1)
assert not(root/'rejected.png').exists()
result['assertions']={'canonical_reexport_equal':True,'png_and_all_raw_npy_byteexact':True,'actual_old_renderer_profile_rejected_without_png':True}
result['actual_recipe']=json.loads((root/'recipe.json').read_text())
Path('/private/tmp/cell-raytrace-rt3c-recipe-results.json').write_text(json.dumps(result,indent=2)+'\n')
print('current Rover reexport/PNG/NPY byteexact; actual RT3b profile rejected')
