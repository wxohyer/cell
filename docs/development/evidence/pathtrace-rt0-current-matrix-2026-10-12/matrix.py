#!/usr/bin/env python3
"""RT0 declared current baseline. Serial actual jobs; immutable checkpoints; no retry."""
import argparse, json, os, subprocess, hashlib, time, statistics, sys
from pathlib import Path
Q=Path('/Volumes/App/codex/Cell-raytrace-qa/rt0-rt9-completion-01/v04')
BINARY=Q.parent/'v03c/bin/headless'
SEEDS=list(range(81,89));SPPS=[16,64,256];ABIS=['compact4','extended8'];REFERENCE_SEED=999;REFERENCE_SPP=1024
PAYLOADS=['image.png','beauty-rgba.npy','albedo-rgb.npy','normal-rgb.npy','samples.npy']
def sha(path):
 h=hashlib.sha256()
 with Path(path).open('rb') as f:
  for b in iter(lambda:f.read(1024*1024),b''):h.update(b)
 return h.hexdigest()
def save_new(path,value):
 path.parent.mkdir(parents=True,exist_ok=True)
 with path.open('x') as f:json.dump(value,f,indent=2,allow_nan=False);f.write('\n')
def args_for(args,seed,spp,abi):
 pairs=[args[i:i+2] for i in range(0,len(args),2)]
 pairs=[p for p in pairs if p[0] not in ['--seed','--spp','--buffer-abi']]
 return [x for p in pairs for x in p]+['--seed',str(seed),'--spp',str(spp),'--buffer-abi',abi]
def plan():
 inventory=json.loads((Q/'qualification/inventory.json').read_text());qualified=[x for x in inventory['records'] if x['status']=='supported'];jobs=[]
 for fixture in qualified:
  for abi in ABIS:
   for repeat in range(1,6):
    cache=Q/'matrix/caches'/f"{fixture['fixture']}-{abi}-{repeat:02}"
    for temperature in ['cold','warm']:
     jobs.append({'id':f"perf-{fixture['fixture']}-{abi}-{temperature}-{repeat:02}",'phase':'performance','fixture':fixture['fixture'],'abi':abi,'mode':temperature,'repeat':repeat,'seed':81,'spp':16,'cache':str(cache),'source_args':args_for(fixture['source_args'],81,16,abi),'conversion_applicable':'--glb' in fixture['source_args']})
   for seed in SEEDS:
    for spp in SPPS:
     jobs.append({'id':f"quality-{fixture['fixture']}-{abi}-{spp}-{seed}",'phase':'quality','fixture':fixture['fixture'],'abi':abi,'seed':seed,'spp':spp,'source_args':args_for(fixture['source_args'],seed,spp,abi)})
   jobs.append({'id':f"reference-{fixture['fixture']}-{abi}-{REFERENCE_SPP}-{REFERENCE_SEED}",'phase':'self_variance_reference','fixture':fixture['fixture'],'abi':abi,'seed':REFERENCE_SEED,'spp':REFERENCE_SPP,'source_args':args_for(fixture['source_args'],REFERENCE_SEED,REFERENCE_SPP,abi)})
   for seed in SEEDS:
    jobs.append({'id':f"timed-{fixture['fixture']}-{abi}-{seed}",'phase':'same_time','fixture':fixture['fixture'],'abi':abi,'seed':seed,'spp':256,'source_args':args_for(fixture['source_args'],seed,256,abi)})
 p={'schema':'cell.rt0-baseline-full-matrix-plan.v1','baseline':'09934337a8f996169d7c435129559b24869f24b1','binary':str(BINARY),'binary_sha256':sha(BINARY),'script_sha256':sha(__file__),'seeds':SEEDS,'spps':SPPS,'abis':ABIS,'qualified_fixtures':[x['fixture'] for x in qualified],'unqualified_required_records':[x for x in inventory['records'] if x['status']!='supported'],'overall_original_plan_complete':False,'unqualified_cases_not_substituted_or_counted_pass':True,'reference_scope':'1024SPP seed999 self variance diagnostic only; independent full-source bias reference missing','cold_scope':'5 dedicated empty derived caches and their subsequent warm runs; builtins cache not applicable; no OS/driver cold claim','time_budget_rule':'Per fixture, max of the two ABI warm n5 medians of sampling_to_target_and_final_readback at16SPP; freeze after performance before quality/time phase','metric_predeclared':'Linear beauty RGBA/coverage MSE RMSE; fixed PNG RGBA PSNR and SSIM Gaussian11 sigma1.5; reference-defined two-pixel edge ROI; bright-reference q99 firefly diagnostics; finite/invalid counts. Self variance metrics never unbiasedness proof. No invented numeric pass threshold.','jobs':jobs}
 save_new(Q/'matrix/plan.json',p);print('plan',len(jobs),'actual jobs',flush=True)
def execute(job,binary):
 d=Q/'matrix/jobs'/job['id'];d.mkdir(parents=True)
 env=os.environ.copy();env.update(TMPDIR=str(Q/'tmp'),NO_COLOR='true');env.pop('RAYTRACE_ASSET_CACHE_DIR',None)
 if 'cache' in job:
  cache=Path(job['cache'])
  if job['mode']=='cold':cache.mkdir(parents=True);assert not any(cache.iterdir())
  else:assert cache.is_dir()
  env['RAYTRACE_ASSET_CACHE_DIR']=str(cache)
 command=[str(binary),*job['source_args'],'--out',str(d/'image.png'),'--capture-npy',str(d/'raw'),'--write-recipe',str(d/'recipe.json'),'--performance-report',str(d/'performance.json')]
 if job['phase']=='same_time':command+=['--comparison-seconds',str(job['time_budget_seconds'])]
 save_new(d/'command.json',command);save_new(d/'started.json',{'pid':os.getpid(),'started_unix':time.time(),'job':job})
 begin=time.monotonic()
 try:
  with (d/'stdout.log').open('w') as f:child=subprocess.run(command,env=env,stdout=f,stderr=subprocess.STDOUT,timeout=900)
 except subprocess.TimeoutExpired:
  save_new(d/'result.json',{'status':'watchdog_timeout','job':job,'elapsed':time.monotonic()-begin});raise
 record={'job':job,'exit_code':child.returncode,'process_wall_seconds':time.monotonic()-begin,'status':'failed'}
 if child.returncode:
  record['error_tail']=(d/'stdout.log').read_text()[-5000:];save_new(d/'result.json',record);raise RuntimeError(job['id']+' failed, retained without retry')
 report=json.loads((d/'performance.json').read_text());actual=report['actual_output'];assert actual['invalid_samples']==0 and actual['min_spp']==actual['max_spp'] and actual['min_spp']>0
 if job['phase']!='same_time':assert actual['target_complete'] and actual['min_spp']==job['spp']
 assert report['source_stages']['complete'] and report['host_batches']['valid']
 if job.get('conversion_applicable'):
  phases={x['phase']:x for x in report['source_stages']['phases']};assert phases['node_child']['ran']==(job['mode']=='cold')
 files=[d/'image.png',*sorted((d/'raw').glob('*.npy'))];assert len(files)==5
 record.update(status='passed',identity=report['identity'],actual_output=actual,adapter=report['adapter'],payload_sha256={x.name:sha(x) for x in files},wall_seconds=report['wall_seconds'],cpu_peak=report['managed_cpu_budget'],gpu_peak=report['managed_gpu_budget'])
 save_new(d/'result.json',record);return record
def freeze_time_budgets(p):
 path=Q/'matrix/time-budgets.json'
 if path.exists():return json.loads(path.read_text())
 budgets={}
 for fixture in p['qualified_fixtures']:
  medians={}
  for abi in ABIS:
   rows=[json.loads((Q/'matrix/jobs'/j['id']/'result.json').read_text()) for j in p['jobs'] if j['phase']=='performance' and j['fixture']==fixture and j['abi']==abi and j['mode']=='warm']
   assert len(rows)==5 and all(x['status']=='passed' for x in rows)
   medians[abi]=statistics.median(x['wall_seconds']['sampling_to_target_and_final_readback'] for x in rows)
  budgets[fixture]={'seconds':max(.001,max(medians.values())),'warm_n5_medians':medians,'rule':p['time_budget_rule']}
 save_new(path,budgets);return budgets
def run():
 p=json.loads((Q/'matrix/plan.json').read_text());assert p['binary_sha256']==sha(BINARY) and p['script_sha256']==sha(__file__)
 # Existing terminal pass artifacts are verified for resume; a started-only job
 # is never automatically restarted. Root must reconcile its live process first.
 done=0
 for phase in ['performance','quality','self_variance_reference','same_time']:
  budgets=freeze_time_budgets(p) if phase!='performance' else None
  for original in p['jobs']:
   if original['phase']!=phase:continue
   job=dict(original)
   if phase=='same_time':job['time_budget_seconds']=budgets[job['fixture']]['seconds']
   d=Q/'matrix/jobs'/job['id']
   if d.exists():
    assert (d/'result.json').exists(),job['id']+' started but terminal unknown; reconcile before continuing'
    result=json.loads((d/'result.json').read_text());assert result['status']=='passed'
    for name,digest in result['payload_sha256'].items():assert sha(d/name if name=='image.png' else d/'raw'/name)==digest
   else:result=execute(job,BINARY)
   done+=1
   progress={'phase':phase,'last':job['id'],'done':done,'planned':len(p['jobs']),'all_supported_jobs_terminal':done==len(p['jobs']),'overall_original_scope_complete':False}
   (Q/'matrix/progress.json').write_text(json.dumps(progress,indent=2)+'\n');print(done,len(p['jobs']),job['id'],flush=True)
if __name__=='__main__':
 ap=argparse.ArgumentParser();ap.add_argument('action',choices=['plan','run']);args=ap.parse_args();plan() if args.action=='plan' else run()
