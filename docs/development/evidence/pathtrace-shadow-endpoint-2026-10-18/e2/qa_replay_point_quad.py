from pathlib import Path
import hashlib,json,subprocess,os,datetime,sys
q=Path(__file__).parent;root=Path('/Volumes/App/worktrees/da29/Cell')
files=['render/src/pathtrace/shaders/'+n+'.wgsl' for n in ['trace','clearcoat_integrate','clearcoat_controlled_r1','solid_integrate','subsurface']]
backup=q/'point-quad-replay-source';backup.mkdir(exist_ok=False)
current={n:(root/n).read_bytes() for n in files};baseline={n:subprocess.check_output(['git','show','538650fa:'+n],cwd=root) for n in files}
sha=lambda b:hashlib.sha256(b).hexdigest()
metadata={'baseline':'538650fa','current_head':subprocess.check_output(['git','rev-parse','HEAD'],cwd=root,text=True).strip(),'started_utc':datetime.datetime.now(datetime.timezone.utc).isoformat(),'candidate':{n:sha(b) for n,b in current.items()},'baseline_source':{n:sha(b) for n,b in baseline.items()},'test_sha256':sha((root/'render/tests/pathtrace_shadow_endpoint.rs').read_bytes())}
for n,b in current.items():(backup/Path(n).name).write_bytes(b)
env=dict(os.environ,CELL_SHADOW_ENDPOINT_POINT_QUAD='1',CELL_SHADOW_ENDPOINT_POINT_ONLY='1',CELL_PATHTRACE_SHADOW_ENDPOINT_CAPTURE_DIR=str(q/'gpu/point-quad-before'))
cmd=['cargo','test','--locked','--offline','-p','render','--features','pathtrace','--test','pathtrace_shadow_endpoint','light_types_respect_physical_front_and_behind_blockers_two_abis','--','--ignored','--test-threads=1','--nocapture']
try:
 for n,b in baseline.items():
  if (root/n).read_bytes()!=current[n]:raise RuntimeError('Candidate changed before baseline substitution: '+n)
  (root/n).write_bytes(b)
 metadata['old_exit']=subprocess.run(['python3',str(q/'run.py'),'qa-point-quad-before','--',*cmd],cwd=root,env=env).returncode
finally:
 conflicts=[]
 for n,b in current.items():
  actual=(root/n).read_bytes()
  if actual not in [baseline[n],b]:conflicts.append(n)
  else:(root/n).write_bytes(b)
 metadata['restore_conflicts']=conflicts
 metadata['candidate_restored']=not conflicts and all((root/n).read_bytes()==b for n,b in current.items())
 (q/'point-quad-replay.json').write_text(json.dumps(metadata,indent=2)+'\n')
 if conflicts:raise RuntimeError('Concurrent changes preserved; candidate backup in '+str(backup)+': '+str(conflicts))
assert metadata['candidate_restored']
env['CELL_PATHTRACE_SHADOW_ENDPOINT_CAPTURE_DIR']=str(q/'gpu/point-quad-after')
metadata['new_exit']=subprocess.run(['python3',str(q/'run.py'),'qa-point-quad-after','--',*cmd],cwd=root,env=env).returncode
metadata['candidate_unchanged_after']=all((root/n).read_bytes()==b for n,b in current.items())
(q/'point-quad-replay.json').write_text(json.dumps(metadata,indent=2)+'\n')
print(json.dumps(metadata,indent=2))
# Diagnostic may capture an existing failure; never label either nonzero gate passing.
sys.exit(0 if metadata['candidate_unchanged_after'] else 2)
