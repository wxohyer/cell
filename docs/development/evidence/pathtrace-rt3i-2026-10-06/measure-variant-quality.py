#!/usr/bin/env python3
import json,hashlib
from pathlib import Path
import numpy as np
q=Path('/Volumes/App/Cell-RT3i-QA');import sys
case=sys.argv[1];d=q/('quality-'+case);names=['original','filtered','point'];ref=np.load(d/'reference-point/beauty-rgba.npy')[:,:,:3].astype(float)
r={'note':'Finite point-filtered reference estimates the existing implemented normal-map shader. It is not physical displacement truth or an exact GGX convolution. Three paths use different filtering policies.','reference':{n:float(np.load(d/('reference-'+n)/'beauty-rgba.npy')[:,:,:3].mean()) for n in names},'groups':{},'guides_equal':{}}
h=lambda p:hashlib.sha256(p.read_bytes()).hexdigest()
for spp in [16,64]:
 group={}
 for n in names:
  a=np.stack([np.load(d/f'{n}-{spp}-{seed}/beauty-rgba.npy')[:,:,:3].astype(float) for seed in range(81,89)])
  means=a.mean(axis=(1,2,3));group[n]={'mean_rgb':float(means.mean()),'mean_sem':float(means.std(ddof=1)/np.sqrt(8)),'seed_variance_mean':float(a.var(axis=0,ddof=1).mean()),'mse_to_point1024':float(((a-ref)**2).mean()),'per_seed_means':means.tolist()}
 r['groups'][str(spp)]=group
 for seed in range(81,89):
  r['guides_equal'][f'{spp}-{seed}']={n:h(d/f'original-{spp}-{seed}'/n)==h(d/f'filtered-{spp}-{seed}'/n) for n in ['normal-rgb.npy','albedo-rgb.npy','samples.npy']}
r['reference_mse']={n:float(((np.load(d/('reference-'+n)/'beauty-rgba.npy')[:,:,:3]-ref)**2).mean()) for n in names}
for n in names:
 p=d/('reference-'+n);meta=json.loads((p/'metadata.json').read_text());assert all(h(p/f['path'])==f['sha256'] for f in meta['files'])
(q/('quality-'+case+'-observations.json')).write_text(json.dumps(r,indent=2)+'\n');print(json.dumps({k:r[k] for k in ['reference','reference_mse','groups']},indent=2))
