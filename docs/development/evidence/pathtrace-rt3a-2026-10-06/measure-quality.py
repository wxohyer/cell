from pathlib import Path
import json,time,subprocess,hashlib
import numpy as np
from PIL import Image
root=Path('/private/tmp/cell-raytrace-ca75-captures-20261006/rt3a-guide-quality')
runs=json.loads(Path('/private/tmp/cell-raytrace-rt3a-quality-runs.json').read_text()); entries={r['label']:r for r in runs['runs']}
assert all(r['exit_code']==0 for r in runs['runs'])
def decoded_png(p):
 a=np.asarray(Image.open(p).convert('RGBA'),dtype=np.float64)/255.
 color=a[:,:,:3];color=np.where(color<=.04045,color/12.92,((color+.055)/1.055)**2.4)
 # The measured display image uses linear 18% grey behind the actual PNG alpha.
 color=color*a[:,:,3:4]+.18*(1-a[:,:,3:4])
 return np.where(color<=.0031308,12.92*color,1.055*np.maximum(color,0)**(1/2.4)-.055)
def box(a):
 p=np.pad(a,((3,3),(3,3),(0,0)),mode='reflect');i=np.pad(p.cumsum(0).cumsum(1),((1,0),(1,0),(0,0)))
 return (i[7:,7:]-i[:-7,7:]-i[7:,:-7]+i[:-7,:-7])/49.
def metrics(actual,reference,mask=None):
 delta=(actual-reference)**2
 selected=delta if mask is None else delta[mask]
 mse=float(selected.mean());psnr=float(-10*np.log10(max(mse,1e-30)))
 ax=box(actual);ay=box(reference);xx=np.maximum(0,box(actual*actual)-ax*ax);yy=np.maximum(0,box(reference*reference)-ay*ay);xy=box(actual*reference)-ax*ay
 ssim=((2*ax*ay+.01**2)*(2*xy+.03**2))/((ax*ax+ay*ay+.01**2)*(xx+yy+.03**2))
 return {'mse':mse,'psnr_db':psnr,'ssim_7x7_uniform':float((ssim if mask is None else ssim[mask]).mean())}
reference=decoded_png(root/'reference-1024.png');ref_hdr=np.load(root/'reference-1024-linear/beauty-rgba.npy');alpha=ref_hdr[:,:,3]
edge=(alpha>0) & (alpha<1)
# Also include a one-pixel band around geometric alpha changes (binary silhouette).
grad=np.zeros(alpha.shape,bool);grad[1:]|=np.abs(alpha[1:]-alpha[:-1])>1e-6;grad[:,1:]|=np.abs(alpha[:,1:]-alpha[:,:-1])>1e-6;edge|=grad
result={'baseline':'aa32e9ec','reference':'reference-1024,seed701,raw,self reference for variance only','display_metric':'sRGB encoded composite over linear18%grey, exposure0,existingACES fit; SSIM7x7 uniform reflect boundaries,C1=.01^2,C2=.03^2','edge_pixels':int(edge.sum()),'groups':[],'runs':[]}
for spp in [16,64,256]:
 group={'spp':spp,'before':[],'after':[],'raw_pairs_identical':True,'raw_stats':[]}
 for seed in range(81,89):
  pair=[]
  for version in ['before','after']:
   label=f'{version}-{spp}-{seed}';pixel=decoded_png(root/(label+'.png'));metric=metrics(pixel,reference);metric['edge']=metrics(pixel,reference,edge);metric.update(seed=seed,label=label,wall_seconds=entries[label]['wall_seconds']);group[version].append(metric);result['runs'].append(metric)
   hdr=np.load(root/(label+'-linear/beauty-rgba.npy'));pair.append(hdr)
  assert pair[0].shape==pair[1].shape
  group['raw_pairs_identical'] &= bool(np.array_equal(pair[0],pair[1]))
  group['raw_stats'].append({'seed':seed,'hdr_rgb_mse':float(np.mean((pair[1][:,:,:3].astype(np.float64)-ref_hdr[:,:,:3])**2))})
 for version in ['before','after']:
  group[version+'_mean']={key:float(np.mean([m[key] for m in group[version]])) for key in ['psnr_db','ssim_7x7_uniform','wall_seconds']}
  group[version+'_mean']['edge_psnr_db']=float(np.mean([m['edge']['psnr_db'] for m in group[version]]))
 result['groups'].append(group)
for group in result['groups']:
 for version in ['before','after']:
  sample_images=np.stack([decoded_png(root/f'{version}-{group["spp"]}-{seed}.png') for seed in range(81,89)])
  group[version+'_fixed_pose_seed_variance']=float(np.var(sample_images,axis=0,ddof=1).mean())
  group[version+'_mean']['wall_std_seconds']=float(np.std([m['wall_seconds'] for m in group[version]],ddof=1))
Path('/private/tmp/cell-raytrace-rt3a-quality-metrics.json').write_text(json.dumps(result,indent=2)+'\n')
for g in result['groups']:print(g['spp'],'raw exact',g['raw_pairs_identical'],'before',g['before_mean'],'after',g['after_mean'],flush=True)
assert all(g['raw_pairs_identical'] for g in result['groups'])
