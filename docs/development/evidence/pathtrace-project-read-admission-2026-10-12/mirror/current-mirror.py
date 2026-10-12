from pathlib import Path
import json, hashlib, subprocess, sys, math
q=Path(__file__).parent
old=Path('/Volumes/App/codex/Cell-raytrace-qa/cycles-reference-02-mirror')
sys.path.insert(0,'/Volumes/App/codex/Cell-raytrace-qa/cycles-reference-01')
from read_exr import decode
sha=lambda p:hashlib.sha256(p.read_bytes()).hexdigest()
ident=json.loads((old/'cell-mirror-01/project-identities.json').read_text())
gate=json.loads((old/'pre-reference-gates-01.json').read_text())
project=Path(ident['project']); binary=q.parent/'bin/cell_render_recipe'
files=lambda:{str(p.relative_to(project)):sha(p) for p in sorted(project.rglob('*')) if p.is_file()}
before=files();rows=[]
seal=json.loads((q.parent/'binary-01.json').read_text());assert sha(binary)==seal['sha256']
(q/'mirror-preregistered.json').write_text(json.dumps({'gate':gate,'gate_sha256':sha(old/'pre-reference-gates-01.json'),'source_project_files':before,'identity':ident,'binary':seal,'scope':'V06a2.1 same original CLI source and mirror gate; private CPU admission change; independent bias/whole budget still open'},indent=2)+'\n')
for abi in ['compact4','extended8']:
 out=q/('mirror-'+abi+'-01')
 cmd=[str(binary),'--project',str(project),'--recipe-asset',ident['recipe_asset'],'--out',str(out),'--timeout','60','--abi',abi,'--mode','render','--format','exr']
 with (q/('mirror-'+abi+'-01.log')).open('x') as log:
  r=subprocess.run(cmd,stdout=log,stderr=subprocess.STDOUT,timeout=90)
 assert r.returncode==0,(abi,r.returncode)
 report=json.loads((out/'report.json').read_text());pixels=decode(out/'image.exr')['pixels']
 err=max(abs(v-gate['expected_RGB'][c]) for row in pixels for c,v in enumerate(row[:3]))
 assert all(row[3]==1 and all(math.isfinite(v) and v>=0 for v in row) for row in pixels)
 assert report['actual_abi']==abi and report['completed_spp']==report['min_spp']==report['max_spp']==64
 assert report['invalid_samples']==0 and report['gpu_pending_frames']==0 and report['gpu_validation_verified']
 rows.append({'abi':abi,'command':cmd,'exit_code':r.returncode,'max_abs_vs_original_analytic':err,'original_gate':gate['reference_and_Cell_max_abs_gate'],'original_gate_pass':err<=gate['reference_and_Cell_max_abs_gate'],'image_sha256':sha(out/'image.exr'),'report_sha256':sha(out/'report.json'),'sample_rgb':pixels[0][:3]})
assert before==files() and sha(binary)==seal['sha256']
(q/'current-mirror-proof.json').write_text(json.dumps({'rows':rows,'two_abi_exact':rows[0]['image_sha256']==rows[1]['image_sha256'],'project_unchanged':True,'original_gate_unchanged':True,'overall_original_gate_pass':all(r['original_gate_pass'] for r in rows)},indent=2)+'\n')
print(json.dumps(rows,indent=2))
