#!/usr/bin/env python3
import json,subprocess,hashlib
from pathlib import Path
q=Path('/Volumes/App/Cell-RT3i-QA');bin=Path('/Volumes/App/Cell-RT3e-QA/cargo-target/debug/headless');records=[]
for case,folder in [('steep','quality'),('moderate','quality-moderate'),('gentle','quality-gentle')]:
 for profile in ['original','filtered','point']:
  source=q/folder/f'{profile}-64-81.json';d=json.loads(source.read_text());d['parameters']['output']['exposure_ev']=-2
  recipe=q/f'{case}-{profile}-ev-2.json';recipe.write_text(json.dumps(d,indent=2)+'\n');out=q/f'{case}-{profile}-ev-2.png';cmd=[str(bin),'--recipe',str(recipe),'--out',str(out)]
  with out.with_suffix('.log').open('wb') as f:r=subprocess.run(cmd,stdout=f,stderr=subprocess.STDOUT)
  records.append({'case':case,'profile':profile,'source_recipe':str(source),'display_only_edit':{'exposure_ev':-2},'command':cmd,'exit':r.returncode,'binary_sha256':hashlib.sha256(bin.read_bytes()).hexdigest()});(q/'visible-exports.json').write_text(json.dumps(records,indent=2)+'\n');print(case,profile,r.returncode,flush=True)
  if r.returncode:raise SystemExit(r.returncode)
