from pathlib import Path
import json,hashlib,subprocess,time
base=Path('/Volumes/App/codex/Cell-raytrace-qa/closeout-c0-c5-2026-10-12'); out=base/'c3'
plan=json.loads((base/'c0-c3/c3-c4-short-plan01.json').read_text())
project=Path(plan['fixtures'][0]['project'])
def manifest(): return {str(p.relative_to(project)):hashlib.sha256(p.read_bytes()).hexdigest() for p in sorted(project.rglob('*')) if p.is_file()}
before=manifest();(out/'project-before.json').write_text(json.dumps(before,indent=2)+'\n')
binary=base/'c1/bin/cell_render_recipe-oidn-c1-01'
assert hashlib.sha256(binary.read_bytes()).hexdigest()=='668110f3eaa711dc0b18a192c242770a686cf80d82c5cc7c739073939a4307f6'
results=[]
for case in plan['minimal_C3_commands']:
 cmd=case['command'][:];cmd[0]=str(binary); cmd[cmd.index('--out')+1]=str(out/case['case']);assert not Path(cmd[cmd.index('--out')+1]).exists()
 start=time.time()
 with (out/(case['case']+'.log')).open('x') as log:r=subprocess.run(cmd,stdout=log,stderr=subprocess.STDOUT)
 result={'case':case['case'],'command':cmd,'exit':r.returncode,'expected_exit':case['expected_exit'],'seconds':time.time()-start,'output_exists':(out/case['case']).exists()}; results.append(result)
 (out/'runs.json').write_text(json.dumps(results,indent=2)+'\n');print(result,flush=True)
 assert r.returncode==case['expected_exit']
after=manifest();(out/'project-after.json').write_text(json.dumps(after,indent=2)+'\n');assert before==after
print('Project unchanged; all expected exits',flush=True)
