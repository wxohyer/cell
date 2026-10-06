import hashlib,json,os,shutil,subprocess
from pathlib import Path
q=Path('/Volumes/App/codex/Cell-raytrace-qa/rt4a'); repo=Path('/Volumes/App/worktrees/ca75/Cell')
bin=q/'bin/headless-source-alpha-m35'
assert not bin.exists()
with Path('/Volumes/App/codex/Cell-RT3e-QA/cargo-target/debug/headless').open('rb') as src, bin.open('xb') as dst: shutil.copyfileobj(src,dst,1024*1024)
bin.chmod(0o755)
batch=q/'source-identity-cli';batch.mkdir()
plan=json.loads((q/'runs/baseline-m33-clean/plan.json').read_text()); old=Path(plan['jobs'][0]['directory'])
raw_command=plan['jobs'][0]['command']; reference=old
def sha(p):return hashlib.sha256(p.read_bytes()).hexdigest()
def execute(name,command,expected=0):
 folder=batch/name;folder.mkdir()
 with (folder/'stdout.txt').open('xb') as out:
  result=subprocess.run(command,cwd=repo,env={**os.environ,'TMPDIR':str(q/'tmp')},stdout=out,stderr=subprocess.STDOUT,timeout=120)
 record={'command':command,'exit_code':result.returncode,'binary_sha256':sha(bin)}
 (folder/'result.json').write_text(json.dumps(record,indent=2)+'\n')
 assert result.returncode==expected,record
 return folder
folder=batch/'source';command=[str(bin)]+[v.replace(str(old),str(folder)) for v in raw_command[1:]]
first=execute('source',command)
folder=batch/'replay';command=[str(bin),'--recipe',str(first/'recipe.json'),'--out',str(folder/'output.png'),'--capture-npy',str(folder/'raw'),'--write-recipe',str(folder/'recipe.json'),'--timeout','120']
second=execute('replay',command)
checks={}
for name in ['output.png','raw/beauty-rgba.npy','raw/albedo-rgb.npy','raw/normal-rgb.npy','raw/samples.npy']:
 sums=[sha(p/name) for p in [reference,first,second]];assert len(set(sums))==1,(name,sums);checks[name]=sums[0]
assert (first/'recipe.json').read_bytes()==(second/'recipe.json').read_bytes()
assert (first/'recipe.json').read_bytes()!=(reference/'recipe.json').read_bytes()
folder=batch/'reject-old';command=[str(bin),'--recipe',str(reference/'recipe.json'),'--out',str(folder/'unexpected.png')]
rejected=execute('reject-old',command,1)
assert not (rejected/'unexpected.png').exists()
assert 'renderer' in (rejected/'stdout.txt').read_text()
summary={'complete':True,'opaque_png_and_four_npy_match_m33':True,'new_recipe_replay_bytes_match':True,'old_profile_rejected_without_png':True,'output_sha256':checks,'new_recipe_sha256':sha(first/'recipe.json'),'old_recipe_sha256':sha(reference/'recipe.json'),'binary_sha256':sha(bin)}
(batch/'summary.json').write_text(json.dumps(summary,indent=2)+'\n');print(json.dumps(summary,indent=2))
