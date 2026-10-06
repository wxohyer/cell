#!/usr/bin/env python3
import hashlib,json
from pathlib import Path
import numpy as np
from PIL import Image
q=Path('/Volumes/App/Cell-RT3h-QA')
def sha(p):return hashlib.sha256(p.read_bytes()).hexdigest()
result={'note':'PNG code statistics are observations, not HDR energy ratios or unbiasedness/quality scores. DropMesh transfer and Linear implementation unverified. No alignment or resampling applied.','outputs':{}}
for name,p in [('drop-linear',q/'dropmesh/dropmesh-common-260-raw-linear.png'),('drop-aces',q/'dropmesh/dropmesh-common-260-raw-aces.png'),('cell-linear',q/'linear.png'),('cell-fitted',q/'fitted.png'),('cell-filtered',q/'filtered.png')]:
 im=Image.open(p);a=np.array(im.convert('RGBA')).astype(np.float64)/255
 rgb=a[:,:,:3];alpha=a[:,:,3];y,x=np.indices(alpha.shape)
 result['outputs'][name]={'sha256':sha(p),'size':im.size,'mode':im.mode,'png_info':{k:str(v) for k,v in im.info.items()},'coverage_area':float(alpha.sum()),'centroid':[float((x*alpha).sum()/alpha.sum()),float((y*alpha).sum()/alpha.sum())],'coverage_weighted_code_luma':float(((rgb@np.array([.2126,.7152,.0722]))*alpha).sum()/alpha.sum()),'saturated_rgb_channel_fraction_of_opaque_pixels':float((rgb[alpha>.99]>=1).mean())}
for name in ['fitted','linear','linear-replay','filtered','filtered-hdr']:
 meta=json.loads((q/name/'metadata.json').read_text());checks={f['path']:sha(q/name/f['path'])==f['sha256'] and (q/name/f['path']).stat().st_size==f['bytes'] for f in meta['files']}
 samples=np.load(q/name/'samples.npy');assert samples.dtype==np.dtype('<u4') and samples.shape==(512,512,1) and (samples==260).all()
 result[name+'-manifest']={'payload_hashes_valid':checks,'actual_spp':meta['actual_spp'],'profile':meta['capture']['profile'],'display':meta['requested_display']}
raw=np.load(q/'filtered/beauty-rgba.npy');filtered=np.load(q/'filtered-hdr/beauty-rgba.npy')
result['oidn']={'alpha_equal':bool(np.array_equal(raw[:,:,3],filtered[:,:,3])),'beauty_changed':bool(not np.array_equal(raw[:,:,:3],filtered[:,:,:3])),'guides_equal':{n:sha(q/'filtered'/n)==sha(q/'filtered-hdr'/n) for n in ['albedo-rgb.npy','normal-rgb.npy','samples.npy']},'raw_equal_to_unfiltered_run':sha(q/'filtered/beauty-rgba.npy')==sha(q/'fitted/beauty-rgba.npy')}
result['cell-raw-hdr']={'min':float(raw.min()),'max':float(raw.max()),'finite':bool(np.isfinite(raw).all()),'shape':list(raw.shape)}
(q/'comparison-observations.json').write_text(json.dumps(result,indent=2)+'\n')
print(json.dumps({k:v['coverage_weighted_code_luma'] for k,v in result['outputs'].items()},indent=2));print(result['oidn'])
