#!/usr/bin/env python3
"""CPU-only archived V04 vs V05P diagnostics. No renderer or new pass thresholds."""
import hashlib,importlib.util,json,statistics
from pathlib import Path
import numpy as np
Q=Path(__file__).resolve().parent
ORIGINAL=Q.parents[1]/'v04'
CANDIDATE=Q/'candidate'
def read(p):return json.loads(p.read_text())
def sha(p):return hashlib.sha256(p.read_bytes()).hexdigest()
def seal(p):return {'path':str(p),'sha256':sha(p)}
def load_functions():
 plan=read(Q/'common-reference-plan.json')
 assert sha(ORIGINAL/'metrics.py')==plan['original_metrics']['sha256']
 spec=importlib.util.spec_from_file_location('archived_v04_metrics',ORIGINAL/'metrics.py')
 module=importlib.util.module_from_spec(spec);spec.loader.exec_module(module)
 return module,plan

def main():
 m,shared=load_functions()
 assert sha(Path(__file__))==shared['common_metrics_sha256'],'Metric script changed after predeclaration'
 for entry in [shared['original_certificate'],shared['original_metric_definitions'],shared['original_time_windows']]:
  assert sha(Path(entry['path']))==entry['sha256'],'Original archive changed'
 before_cert=read(ORIGINAL/'matrix/postvalidation.json');after_cert=read(CANDIDATE/'matrix/postvalidation.json')
 for cert in [before_cert,after_cert]:
  assert cert.get('passed') is True and cert['checked_jobs']==344 and not cert['errors'],'Full terminal postvalidation required'
 assert after_cert['common_reference_plan_sha256']==sha(Q/'common-reference-plan.json')
 assert after_cert['common_metrics_source_sha256']==sha(Path(__file__))
 assert after_cert['time_windows_byte_exact_to_V04'] and not after_cert['candidate_warm_medians_used_to_change_windows']
 assert (ORIGINAL/'matrix/time-budgets.json').read_bytes()==(CANDIDATE/'matrix/time-budgets.json').read_bytes()
 output={'schema':'cell.rt0-v05p-common-archived-reference-diagnostics.v1',
  'source_sha256':sha(Path(__file__)),'predeclared_plan_sha256':sha(Q/'common-reference-plan.json'),
  'original_certificate':seal(ORIGINAL/'matrix/postvalidation.json'),'candidate_certificate':seal(CANDIDATE/'matrix/postvalidation.json'),
  'scope':shared['scope'],'definitions':m.DEFINITION,'common_reference_metrics':[],
  'candidate_own_reference_diagnostics':[],'seed_groups':[],'performance':{},'paired_comparison':[],
  'score_thresholds_added':False,'independent_bias_certified':False,'speed_or_default_adoption_certified':False}
 for fixture in shared['fixtures']:
  fixed=shared['references'][fixture]
  for entry in fixed['sealed_files']:assert sha(Path(entry['path']))==entry['sha256'],'Common reference payload changed'
  ref,refpng=m.arrays(Path(fixed['folder']));mask=m.edge_roi(refpng)
  assert hashlib.sha256(mask.astype(np.uint8).tobytes()).hexdigest()==fixed['edge_roi_mask_sha256']
  ref_luma=np.einsum('ijk,k->ij',ref[:,:,:3],[.2126,.7152,.0722])
  threshold=10*max(float(np.quantile(ref_luma,.99)),1e-6)
  assert threshold==fixed['bright_tail_threshold']
  for version,root in [('original',ORIGINAL),('candidate',CANDIDATE)]:
   plan=read(root/'matrix/plan.json');records={j['id']:read(root/'matrix/jobs'/j['id']/'result.json') for j in plan['jobs']}
   for abi in plan['abis']:
    own,ownpng=m.arrays(root/'matrix/jobs'/f'reference-{fixture}-{abi}-1024-999');ownmask=m.edge_roi(ownpng)
    for phase in ['quality','same_time']:
     for target in ([16,64,256] if phase=='quality' else [256]):
      jobs=[j for j in plan['jobs'] if j['fixture']==fixture and j['abi']==abi and j['phase']==phase and j['spp']==target]
      assert len(jobs)==8 and sorted(j['seed'] for j in jobs)==list(range(81,89))
      group=[];actual=[]
      for job in jobs:
       folder=root/'matrix/jobs'/job['id'];linear,png=m.arrays(folder);record=records[job['id']]
       metric=m.compare(linear,png,ref,refpng,mask)
       assert metric['bright_tail_threshold']==threshold and metric['edge_roi_pixels']==fixed['edge_roi_pixels']
       metric.update(version=version,job_id=job['id'],fixture=fixture,abi=abi,phase=phase,seed=job['seed'],target_spp=job['spp'],actual_spp=record['actual_output']['min_spp'],reference='original-V04-compact4-1024-seed999',beauty_sha256=record['payload_sha256']['beauty-rgba.npy'])
       if phase=='same_time':
        report=read(folder/'performance.json');metric.update(requested_window_seconds=report['comparison']['requested_sampling_seconds'],actual_sampling_and_drain_seconds=report['comparison']['sampling_and_drain_seconds'],target_complete=report['actual_output']['target_complete'])
       output['common_reference_metrics'].append(metric);group.append(linear);actual.append(metric['actual_spp'])
       if version=='candidate':
        ownmetric=m.compare(linear,png,own,ownpng,ownmask)
        ownmetric.update(version=version,job_id=job['id'],reference='candidate-own-1024-seed999',excluded_from_common_before_after_score=True)
        output['candidate_own_reference_diagnostics'].append(ownmetric)
      stack=np.stack(group)
      output['seed_groups'].append({'version':version,'fixture':fixture,'abi':abi,'phase':phase,'target_spp':target,'actual_spp_by_seed':actual,'seeds':[j['seed'] for j in jobs],
       'mean_linear_rgba_mse_to_common_noisy_reference':float(((stack.mean(axis=0)-ref)**2).mean()),'mean_per_pixel_sample_variance_ddof1':float(stack.var(axis=0,ddof=1).mean()),'reference_error_is_not_independent_bias':True})
    for mode in ['cold','warm']:
     ids=[j['id'] for j in plan['jobs'] if j['fixture']==fixture and j['abi']==abi and j['phase']=='performance' and j['mode']==mode];assert len(ids)==5
     fields={}
     for field in ['source_load_and_prepare','sampling_to_target_and_final_readback','run_entry_to_png_publication','first_complete_cpu_image_from_run_entry','final_readback_separate']:
      vals=[records[i]['wall_seconds'][field] for i in ids];assert all(v is not None for v in vals)
      fields[field]={'n':5,'min':min(vals),'max':max(vals),'mean':statistics.mean(vals),'p50':statistics.median(vals),'stdev':statistics.stdev(vals),'relative_range':(max(vals)-min(vals))/statistics.median(vals)}
     output['performance'][f'{version}/{fixture}/{abi}/{mode}']={'fields':fields,'archived_versions_not_simultaneous':True,'new_window_derived':False}
 lookup={(r['version'],r['job_id']):r for r in output['common_reference_metrics']}
 for row in output['common_reference_metrics']:
  if row['version']!='candidate':continue
  old=lookup[('original',row['job_id'])]
  output['paired_comparison'].append({'job_id':row['job_id'],'phase':row['phase'],'original_actual_spp':old['actual_spp'],'candidate_actual_spp':row['actual_spp'],
   'fixed_seed_and_requested_target':True,'same_common_reference_roi_threshold':True,
   'linear_rgba_mse_delta_candidate_minus_original':row['linear_rgba_mse']-old['linear_rgba_mse'],
   'display_rgba_mse_delta_candidate_minus_original':row['display_rgba_mse']-old['display_rgba_mse'],
   'equal_actual_sampling_seconds_claimed':False,'algorithm_improvement_claimed':False})
 assert len(output['common_reference_metrics'])==512 and len(output['candidate_own_reference_diagnostics'])==256
 assert len(output['seed_groups'])==64 and len(output['paired_comparison'])==256
 with (Q/'common-analysis.json').open('x') as f:json.dump(output,f,indent=2,allow_nan=False);f.write('\n')
 print(json.dumps({'common_metrics':512,'candidate_own_diagnostics':256,'seed_groups':64,'output':str(Q/'common-analysis.json')}))
if __name__=='__main__':main()
