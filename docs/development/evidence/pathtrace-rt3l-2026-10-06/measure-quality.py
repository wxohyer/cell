import hashlib,json
from pathlib import Path
import numpy as np

q=Path(__file__).resolve().parent
load=lambda mode,spp,seed:np.load(q/f'{mode}-{spp}-{seed}'/'beauty-rgba.npy').astype(np.float64)
before_ref=load('before',4096,7001);after_ref=load('candidate',4096,7001)
ref=(before_ref+after_ref)*.5;mask=ref[...,3]>=1.
assert mask.sum()>1000 and np.array_equal(before_ref[...,3],after_ref[...,3])
references={'before4096':before_ref,'candidate4096':after_ref,'combined4096':ref}
result=dict(width=128,height=128,object_pixels=int(mask.sum()),
  reference_note='Finite high-SPP estimates, not a physical ground truth; both before and candidate references checked.',
  reference_rgb_mse=float(np.mean((before_ref[mask,:3]-after_ref[mask,:3])**2)),qualities={})
runs=json.loads((q/'quality-runs.json').read_text())
for spp in [16,64]:
 values={mode:np.stack([load(mode,spp,seed) for seed in range(81,89)]) for mode in ['before','candidate']}
 assert np.array_equal(values['before'][...,3],values['candidate'][...,3])
 rows={}
 for mode in values:
  rgb=values[mode][:,mask,:3];means=rgb.mean(axis=1)
  row=dict(rgb_seed_means=means.tolist(),rgb_mean=means.mean(axis=0).tolist(),
           seed_mean_sem=(means.std(axis=0,ddof=1)/np.sqrt(8)).tolist(),
           pixel_seed_variance=float(rgb.var(axis=0,ddof=1).mean()),mse={})
  for name,r in references.items():
   per_seed=np.mean((rgb-r[mask,:3])**2,axis=(1,2))
   row['mse'][name]=dict(mean=float(per_seed.mean()),per_seed=per_seed.tolist(),sem=float(per_seed.std(ddof=1)/np.sqrt(8)))
  elapsed=[r['wall_seconds'] for r in runs if r['name'].startswith(f'{mode}-{spp}-')]
  row['wall_mean_seconds']=float(np.mean(elapsed));rows[mode]=row
 paired=np.array(rows['candidate']['mse']['combined4096']['per_seed'])-np.array(rows['before']['mse']['combined4096']['per_seed'])
 diff=values['candidate'][:,mask,:3].mean(axis=1)-values['before'][:,mask,:3].mean(axis=1)
 result['qualities'][str(spp)]=dict(rows=rows,mse_ratio=rows['candidate']['mse']['combined4096']['mean']/rows['before']['mse']['combined4096']['mean'],
   variance_ratio=rows['candidate']['pixel_seed_variance']/rows['before']['pixel_seed_variance'],
   paired_mse_delta_mean=float(paired.mean()),paired_mse_delta_sem=float(paired.std(ddof=1)/np.sqrt(8)),
   paired_rgb_mean_delta=diff.mean(axis=0).tolist(),paired_rgb_delta_sem=(diff.std(axis=0,ddof=1)/np.sqrt(8)).tolist(),
   alpha_identical=True)
for run in runs:
 p=q/run['name'];meta=json.loads((p/'metadata.json').read_text())
 assert meta['actual_spp']['min']==meta['actual_spp']['max']==int(run['name'].split('-')[1])
 assert all(hashlib.sha256((p/f['path']).read_bytes()).hexdigest()==f['sha256'] for f in meta['files'])
for spp in [16,64]:
 for seed in range(81,89):
  for file in ['albedo-rgb.npy','normal-rgb.npy','samples.npy']:
   assert (q/f'before-{spp}-{seed}'/file).read_bytes()==(q/f'candidate-{spp}-{seed}'/file).read_bytes()
result['manifests_valid']=True;result['guides_alpha_and_samples_unchanged']=True
(q/'quality-observations.json').write_text(json.dumps(result,indent=2)+'\n')
print(json.dumps({s:{k:v for k,v in row.items() if k!='rows'} for s,row in result['qualities'].items()},indent=2))
