#!/usr/bin/env python3
"""Registered current baseline diagnostics, not independent bias certification."""
import json,hashlib,math,statistics
from pathlib import Path
import numpy as np
from PIL import Image
Q=Path('/Volumes/App/codex/Cell-raytrace-qa/rt0-rt9-completion-01/v04')
DEFINITION={'linear':'MSE and RMSE of premultiplied HDR RGBA, plus RGB and coverage separately; no unbounded-HDR PSNR normalization','display':'PNG RGBA normalized0..1; PSNR peak1; per-channel and mean Gaussian11x11 sigma1.5 SSIM, valid interior, C1=.01² C2=.03²','edge_roi':'1024SPP reference PNG: max horizontal/vertical Rec709 luma or alpha difference>.10, dilated twice with8-neighbours; same fixed ROI across all seeds/SPP/ABI','firefly':'Count pixels with finite premultiplied linear Rec709 luminance>10*max(reference luminance q99,1e-6); bright-tail diagnostic, not universal firefly proof','variance':'8seed mean image and sample variance; 1024SPP seed999 is selfreference diagnostic, not independent or noise-free ground truth','historical_metric_comparability':'Current Gaussian11 RGBA diagnostics are separate from historical7x7/grey-composite metrics; never substitute or compare as the same registered metric',
'acceptance':'No invented score threshold/adoption claim; raw repetition/ABI equality, finite/invalid/sample/identity gates separate; unsupported/reference missing remain incomplete'}
def arrays(d):
 a=np.load(d/'raw/beauty-rgba.npy',allow_pickle=False);assert a.shape==(256,256,4) and a.dtype==np.dtype('<f4') and np.isfinite(a).all()
 counts=np.load(d/'raw/samples.npy',allow_pickle=False);assert counts.shape[:2]==(256,256) and counts.min()==counts.max()>0
 png=np.asarray(Image.open(d/'image.png').convert('RGBA'),dtype=np.float64)/255
 return a.astype(np.float64),png
G=np.exp(-np.arange(-5,6,dtype=np.float64)**2/(2*1.5**2));G/=G.sum()
def blur_valid(a):
 # Explicit two separable reductions; no SciPy dependency or extra renderer.
 horizontal=np.lib.stride_tricks.sliding_window_view(a,11,axis=1)
 horizontal=np.tensordot(horizontal,G,axes=([-1],[0]))
 vertical=np.lib.stride_tricks.sliding_window_view(horizontal,11,axis=0)
 return np.tensordot(vertical,G,axes=([-1],[0]))
def ssim(a,b):
 ma=blur_valid(a);mb=blur_valid(b);va=blur_valid(a*a)-ma*ma;vb=blur_valid(b*b)-mb*mb;cov=blur_valid(a*b)-ma*mb
 score=((2*ma*mb+.01**2)*(2*cov+.03**2))/((ma*ma+mb*mb+.01**2)*(va+vb+.03**2))
 return score.mean(axis=(0,1)).tolist()
def edge_roi(b):
 scalar=np.stack([np.einsum('ijk,k->ij',b[:,:,:3],[.2126,.7152,.0722]),b[:,:,3]],axis=2)
 h=np.max(np.abs(np.diff(scalar,axis=1)),axis=2);v=np.max(np.abs(np.diff(scalar,axis=0)),axis=2);mask=np.zeros(b.shape[:2],bool)
 mask[:,:-1]|=h>.10;mask[:,1:]|=h>.10;mask[:-1]|=v>.10;mask[1:]|=v>.10
 for _ in range(2):
  p=np.pad(mask,1);mask=np.logical_or.reduce([p[y:y+256,x:x+256] for y in range(3) for x in range(3)])
 return mask
def compare(linear,png,ref,ref_png,mask):
 error=(linear-ref)**2;display_error=(png-ref_png)**2;display_mse=float(display_error.mean());luma=np.einsum('ijk,k->ij',linear[:,:,:3],[.2126,.7152,.0722]);ref_luma=np.einsum('ijk,k->ij',ref[:,:,:3],[.2126,.7152,.0722]);threshold=10*max(float(np.quantile(ref_luma,.99)),1e-6)
 return {'linear_rgba_mse':float(error.mean()),'linear_rgb_mse':float(error[:,:,:3].mean()),'coverage_mse':float(error[:,:,3].mean()),'linear_rgba_rmse':float(np.sqrt(error.mean())),'display_rgba_mse':display_mse,'display_psnr_db':None if display_mse==0 else -10*math.log10(display_mse),'display_exact':display_mse==0,'display_ssim_per_rgba':ssim(png,ref_png),'edge_roi_pixels':int(mask.sum()),'edge_linear_rgba_mse':float(error[mask].mean()) if mask.any() else None,'edge_display_rgba_mse':float(display_error[mask].mean()) if mask.any() else None,'bright_tail_threshold':threshold,'bright_tail_pixels':int((luma>threshold).sum())}
def analyze():
 certificate=json.loads((Q/'matrix/postvalidation.json').read_text());assert certificate.get('passed') is True and certificate.get('checked_jobs')==344, 'Full independent source/meta/ABI certificate required before metrics'
 assert certificate['metrics_source_sha256']==hashlib.sha256(Path(__file__).read_bytes()).hexdigest(), 'Certificate must cover current metric source'
 p=json.loads((Q/'matrix/plan.json').read_text());rows={}
 for job in p['jobs']:
  d=Q/'matrix/jobs'/job['id'];record=json.loads((d/'result.json').read_text());assert record['status']=='passed';rows[job['id']]=record
 output={'schema':'cell.rt0-current-matrix-diagnostics.v1','definitions':DEFINITION,'baseline':p['baseline'],'all_supported_jobs_completed':True,'overall_original_scope_complete':False,'unqualified_original_cases':p['unqualified_required_records'],'metrics':[],'performance':{},'repetition_byte_gates':[],'abi_byte_gates':[]}
 for fixture in p['qualified_fixtures']:
  for abi in p['abis']:
   reference=Q/'matrix/jobs'/f'reference-{fixture}-{abi}-1024-999';ref,ref_png=arrays(reference);mask=edge_roi(ref_png)
   for phase in ['quality','same_time']:
    for spp in (p['spps'] if phase=='quality' else [None]):
     jobs=[j for j in p['jobs'] if j['fixture']==fixture and j['abi']==abi and j['phase']==phase and (spp is None or j['spp']==spp)];assert len(jobs)==8
     group=[]
     for job in jobs:
      linear,png=arrays(Q/'matrix/jobs'/job['id']);metric=compare(linear,png,ref,ref_png,mask);metric.update(job_id=job['id'],fixture=fixture,abi=abi,phase=phase,target_spp=job['spp'],actual_spp=rows[job['id']]['actual_output']['min_spp'],seed=job['seed']);output['metrics'].append(metric);group.append(linear)
     stack=np.stack(group);output.setdefault('seed_groups',[]).append({'fixture':fixture,'abi':abi,'phase':phase,'spp':spp,'seeds':p['seeds'],'mean_linear_rgba_mse_to_self_reference':float(((stack.mean(axis=0)-ref)**2).mean()),'mean_per_pixel_sample_variance':float(stack.var(axis=0,ddof=1).mean())})
   for mode in ['cold','warm']:
    ids=[j['id'] for j in p['jobs'] if j['fixture']==fixture and j['abi']==abi and j['phase']=='performance' and j['mode']==mode];assert len(ids)==5
    records=[rows[i] for i in ids];key=f'{fixture}/{abi}/{mode}';output['performance'][key]={'n':5,'derived_cache_applicable':next(j['conversion_applicable'] for j in p['jobs'] if j['id']==ids[0]),'fields':{}}
    for field in ['source_load_and_prepare','sampling_to_target_and_final_readback','run_entry_to_png_publication','first_complete_cpu_image_from_run_entry','final_readback_separate']:
     values=[r['wall_seconds'][field] for r in records];assert all(v is not None for v in values);output['performance'][key]['fields'][field]={'min':min(values),'max':max(values),'mean':statistics.mean(values),'p50':statistics.median(values),'stdev':statistics.stdev(values),'relative_range':(max(values)-min(values))/statistics.median(values)}
    assert all(r['payload_sha256']==records[0]['payload_sha256'] for r in records);output['repetition_byte_gates'].append({'group':key,'five_payloads_exact_across_five':True})
   for repeat in range(1,6):
    cold=rows[f'perf-{fixture}-{abi}-cold-{repeat:02}'];warm=rows[f'perf-{fixture}-{abi}-warm-{repeat:02}'];assert cold['payload_sha256']==warm['payload_sha256']
  ref_left=rows[f'reference-{fixture}-compact4-1024-999'];ref_right=rows[f'reference-{fixture}-extended8-1024-999'];assert ref_left['payload_sha256']==ref_right['payload_sha256']
  canonical_ref,canonical_png=arrays(Q/'matrix/jobs'/f'reference-{fixture}-compact4-1024-999');alternate_ref,alternate_png=arrays(Q/'matrix/jobs'/f'reference-{fixture}-extended8-1024-999');assert np.array_equal(edge_roi(canonical_png),edge_roi(alternate_png))
  for spp in p['spps']:
   for seed in p['seeds']:
    left=rows[f'quality-{fixture}-compact4-{spp}-{seed}'];right=rows[f'quality-{fixture}-extended8-{spp}-{seed}'];assert left['payload_sha256']==right['payload_sha256'];output['abi_byte_gates'].append({'fixture':fixture,'spp':spp,'seed':seed,'all_five_exact':True})
 with (Q/'matrix/analysis.json').open('x') as f:json.dump(output,f,indent=2,allow_nan=False);f.write('\n')
 print('metrics',len(output['metrics']),'ABI byte gates',len(output['abi_byte_gates']),flush=True)
if __name__=='__main__':analyze()
