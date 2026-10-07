from pathlib import Path
import hashlib,json,os,subprocess,statistics,copy
BASE=Path('/Volumes/App/codex/Cell-raytrace-qa/rt4j')
ROOT=Path('/Volumes/App/worktrees/ca75/Cell')
BIN=BASE/'headless-batches'
RUNS=BASE/'runs'/'batch-01'
RUNS.mkdir(parents=True,exist_ok=False)
sha=lambda p: hashlib.sha256(Path(p).read_bytes()).hexdigest()
plan={'baseline':'1e733e54','binary_sha256':sha(BIN),'source_sha256':{p:sha(ROOT/p) for p in ['render/src/pathtrace/job.rs','arena/raytrace/src/job.rs','arena/raytrace/src/batch_diagnostics.rs','arena/raytrace/src/bin/headless.rs']},'size':512,'spp':16,'seed':81,'repeats':3,'tiles':[16384,65536,131072,262144],'abis':['compact4','extended8'],'results':[]}
common=['--size','512','--spp','16','--seed','81','--bounces','6','--denoise','false','--timeout','120']
scenes={'cornell':['--scene','cornell','--background','transparent'], 'rover':['--glb','/Volumes/App/Github/3d-demo-data/models/nasa-m2020/Perseverance.glb','--hdr','/Volumes/App/Github/3d-demo-data/hdri/aristea_wreck_puresky_1k.hdr','--lighting','light-box','--background','white','--stage','none','--texture-edge','512']}
env=os.environ.copy(); env['TMPDIR']=str(BASE/'tmp')
refs={}; rows=[]
for repeat in range(3):
 for scene,args in scenes.items():
  variants=[(a,t) for a in plan['abis'] for t in plan['tiles']]
  if repeat%2: variants.reverse()
  for abi,tile in variants:
   d=RUNS/f'{scene}-{abi}-{tile}-r{repeat}'
   d.mkdir()
   cmd=[str(BIN),*args,*common,'--buffer-abi',abi,'--tile',str(tile),'--out',str(d/'output.png'),'--write-recipe',str(d/'recipe.json'),'--capture-npy',str(d/'npy'),'--performance-report',str(d/'performance.json')]
   with (d/'stdout.log').open('w') as log:
    result=subprocess.run(cmd,cwd=ROOT,env=env,stdout=log,stderr=subprocess.STDOUT,timeout=150)
   assert result.returncode==0,(cmd,result.returncode)
   assert sha(BIN)==plan['binary_sha256']
   report=json.loads((d/'performance.json').read_text())
   batches=report['host_batches']; policy=report['batch_policy']
   assert batches['valid'] and batches['pending_count']==0 and batches['inconsistent_events']==0
   assert batches['sampling']['sample_pixels']==512*512*16
   effective=min(tile,131072)
   assert policy['effective_tile_pixel_limit']==effective
   assert batches['sampling']['max_tile']==effective
   assert batches['sampling']['submitted']==16*(512*512//effective)
   normalized=copy.deepcopy(report['frozen_parameters']); normalized['output'].pop('batch_pixels')
   hashes={'png':sha(d/'output.png'),**{p.name:sha(p) for p in (d/'npy').glob('*.npy')}}
   assert len(hashes)==5,hashes
   identity=(report['identity']['base_prepared_input_sha256'],normalized,hashes)
   if scene not in refs: refs[scene]=identity
   assert identity==refs[scene],(scene,abi,tile,repeat,'input or outputs differ')
   row={'scene':scene,'abi':abi,'requested_tile':tile,'effective_tile':effective,'repeat':repeat,'sample_and_readback_s':report['wall_seconds']['sampling_to_target_and_final_readback'],'run_to_png_s':report['wall_seconds']['run_entry_to_png_publication'],'batch_count':batches['sampling']['submitted'],'submit_to_callback_p95_upper_s':batches['sampling']['submit_to_callback']['p95_upper_seconds'],'submit_to_observed_p95_upper_s':batches['sampling']['submit_to_observed']['p95_upper_seconds'],'encode_mean_s':batches['sampling']['encode_and_finish']['mean_seconds'],'non_sampling_batches':batches['non_sampling']['submitted'],'hashes':hashes,'path':str(d)}
   rows.append(row); print(json.dumps({k:row[k] for k in ['scene','abi','requested_tile','sample_and_readback_s','batch_count','submit_to_callback_p95_upper_s']}),flush=True)
   plan['results'].append({'command':cmd,'path':str(d)})
   (RUNS/'plan.json').write_text(json.dumps(plan,indent=2)+'\n')
summary=[]
for scene in scenes:
 for abi in plan['abis']:
  for tile in plan['tiles']:
   group=[r for r in rows if (r['scene'],r['abi'],r['requested_tile'])==(scene,abi,tile)]
   summary.append({'scene':scene,'abi':abi,'requested_tile':tile,'effective_tile':min(tile,131072),'n':len(group),**{k:statistics.median(r[k] for r in group) for k in ['sample_and_readback_s','run_to_png_s','batch_count','submit_to_callback_p95_upper_s','submit_to_observed_p95_upper_s','encode_mean_s','non_sampling_batches']}})
analysis={'scope':'Host wall observations, one producer/device per process, fixed 512 squared 16 SPP; no GPU timestamps or GUI p95; quantiles are histogram ceilings. Other app/system work and thermal state uncontrolled.','all_png_and_four_npy_identical':True,'all_inputs_equal_except_requested_batch_pixels_and_explicit_abi':True,'summary':summary,'runs':rows}
(RUNS/'analysis.json').write_text(json.dumps(analysis,indent=2)+'\n')
print('DONE',len(rows),flush=True)
