#!/usr/bin/env python3
import hashlib,json
from pathlib import Path
import numpy as np
from PIL import Image
q=Path('/Volumes/App/Cell-RT3h-QA')
sha=lambda p:hashlib.sha256(p.read_bytes()).hexdigest()
r={'comparison':'512x512,270SPP,source camera explicitly reapplied,three emissive panels only,UI OIDN off/on exports; no HDR/transfer parity attestation for DropMesh','outputs':{}}
images={}
for name,p in [('drop-linear',q/'dropmesh/source-camera-common-270-raw-linear.png'),('drop-filtered-linear',q/'dropmesh/source-camera-common-270-denoised-linear.png'),('cell-linear',q/'linear-270.png'),('cell-filtered-linear',q/'linear-270-oidn.png')]:
 a=np.array(Image.open(p));images[name]=a;b=a.astype(float)/255;alpha=b[:,:,3];y,x=np.indices(alpha.shape)
 r['outputs'][name]={'sha256':sha(p),'shape':list(a.shape),'coverage_area':float(alpha.sum()),'centroid':[float((x*alpha).sum()/alpha.sum()),float((y*alpha).sum()/alpha.sum())],'coverage_weighted_code_luma':float(((b[:,:,:3]@np.array([.2126,.7152,.0722]))*alpha).sum()/alpha.sum())}
a=images['drop-linear'][:,:,3]>127;b=images['cell-linear'][:,:,3]>127
r['mask_iou']=float((a&b).sum()/(a|b).sum())
for engine in ['drop','cell']:
 a=images[engine+'-linear'];b=images[engine+'-filtered-linear'];d=np.abs(a[:,:,3].astype(int)-b[:,:,3].astype(int))
 r[engine+'-filter']={'rgb_pixels_changed':int(np.any(a[:,:,:3]!=b[:,:,:3],axis=2).sum()),'alpha_pixels_changed':int((d>0).sum()),'max_alpha_u8_difference':int(d.max())}
for name in ['linear-270','linear-270-oidn','linear-270-filtered']:
 p=q/name;meta=json.loads((p/'metadata.json').read_text());checks={f['path']:sha(p/f['path'])==f['sha256'] and (p/f['path']).stat().st_size==f['bytes'] for f in meta['files']};assert all(checks.values());samples=np.load(p/'samples.npy');assert (samples==270).all() and samples.shape==(512,512,1)
 r[name+'-manifest']={'payloads_valid':checks,'actual_spp':meta['actual_spp'],'capture_profile':meta['capture']['profile']}
r['cell_raw_equal_with_oidn_requested']=all(sha(q/'linear-270'/n)==sha(q/'linear-270-oidn'/n) for n in ['beauty-rgba.npy','samples.npy','albedo-rgb.npy','normal-rgb.npy'])
r['excluded']={'early_pose':{'coverage_area':55634.090196078425,'centroid':[252.11712708521998,286.9587839110919],'files':['dropmesh-common-260-raw-linear.png','dropmesh-common-260-raw-aces.png'],'reason':'camera label retained while pose had changed; excluded from controlled comparison'},'source_camera_260_aces':{'file':'source-camera-common-260-raw-aces.png','sha256':sha(q/'dropmesh/source-camera-common-260-raw-aces.png'),'equals_archived_oidn260':sha(q/'dropmesh/source-camera-common-260-raw-aces.png')==sha(Path('/Volumes/App/worktrees/ca75/Cell/docs/development/evidence/pathtrace-rt3e-2026-10-06/dropmesh-common-260-denoised-aces.png')),'reason':'OIDN UI off but exported bytes exactly match archived filtered260; exclude as fresh Raw; no cache implementation claim'}}
(q/'aligned-comparison-observations.json').write_text(json.dumps(r,indent=2)+'\n')
print(json.dumps(r['outputs'],indent=2));print('IoU',r['mask_iou']);print(r['drop-filter'],r['cell-filter'])
