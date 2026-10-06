from pathlib import Path
import json,hashlib
import numpy as np
from PIL import Image
def display(path):
    a=np.asarray(Image.open(path).convert('RGBA'),dtype=np.float64)/255.
    color=np.where(a[:,:,:3]<=.04045,a[:,:,:3]/12.92,((a[:,:,:3]+.055)/1.055)**2.4)
    color=color*a[:,:,3:4]+.18*(1-a[:,:,3:4])
    return np.where(color<=.0031308,12.92*color,1.055*np.maximum(color,0)**(1/2.4)-.055)
def box(a):
    p=np.pad(a,((3,3),(3,3),(0,0)),mode='reflect')
    i=np.pad(p.cumsum(0).cumsum(1),((1,0),(1,0),(0,0)))
    return (i[7:,7:]-i[:-7,7:]-i[7:,:-7]+i[:-7,:-7])/49.
def metrics(a,b,mask=None):
    delta=(a-b)**2
    mse=float((delta if mask is None else delta[mask]).mean())
    ax=box(a);ay=box(b);xx=np.maximum(0,box(a*a)-ax*ax);yy=np.maximum(0,box(b*b)-ay*ay);xy=box(a*b)-ax*ay
    ssim=((2*ax*ay+.01**2)*(2*xy+.03**2))/((ax*ax+ay*ay+.01**2)*(xx+yy+.03**2))
    return {'mse':mse,'psnr_db':float(-10*np.log10(max(mse,1e-30))), 'ssim':float((ssim if mask is None else ssim[mask]).mean())}

def encode(frame):
    a=frame[:,:,3:4];p=frame[:,:,:3];fg=np.divide(p,a,out=np.zeros_like(p),where=a>0);x=np.maximum(fg,0)
    linear=np.clip((x*(2.51*x+.03))/(x*(2.43*x+.59)+.14),0,1)
    srgb=np.where(linear<=.0031308,12.92*linear,1.055*np.maximum(linear,0)**np.float32(1/2.4)-.055)
    return np.concatenate([np.clip(srgb*255+.5,0,255).astype('uint8'),np.clip(a*255+.5,0,255).astype('uint8')],axis=2)

root=Path('/private/tmp/cell-raytrace-ca75-captures-20261006/rt3c-primary-mips-quality')
old=Path('/private/tmp/cell-raytrace-ca75-captures-20261006/rt3b-prefilter-quality')
old_ref=Path('/private/tmp/cell-raytrace-ca75-captures-20261006/rt3a-guide-quality')
refs={'old':(display(old_ref/'reference-1024.png'),np.load(old_ref/'reference-1024-linear/beauty-rgba.npy').astype(np.float64)),
      'current':(display(root/'reference-1024.png'),np.load(root/'reference-1024-linear/beauty-rgba.npy').astype(np.float64))}
alpha=refs['old'][1][:,:,3];edge=(alpha>0)&(alpha<1)
edge[1:] |= np.abs(alpha[1:]-alpha[:-1])>1e-6
edge[:,1:] |= np.abs(alpha[:,1:]-alpha[:,:-1])>1e-6
roi=np.zeros_like(edge);roi[70:150,75:112]=True;roi[135:184,60:97]=True
result={'baseline':'bc12cffe algorithm; retained RT3b off captures','scope':'24 current 256-square Rover runs and retained 24 old runs, each 16/64/256SPP with seeds81..88, official OIDN2.5.1 High no aux prefilter. Both RAW1024SPP references seed701 are own algorithm references, not independent physical ground truth.', 'display':'Linear18pct gray composite then sRGB; SSIM7x7 uniform reflect C1=.01^2 C2=.03^2','roi':'Same RT3b preselected mast and suspension rectangles; no fine text fixture', 'runs':[], 'groups':[], 'assertions':{}}
alpha_equal=0
for spp in [16,64,256]:
    images={'before':[],'after':[]};raws={'before':[],'after':[]}
    for seed in range(81,89):
        label=f'off-{spp}-{seed}'
        before=np.load(old/(label+'-raw/beauty-rgba.npy'))
        after=np.load(root/(label+'-raw/beauty-rgba.npy'))
        alpha_equal += int(np.array_equal(before[:,:,3],after[:,:,3]))
        for mode,location in [('before',old),('after',root)]:
            raw=np.load(location/(label+'-raw/beauty-rgba.npy'))
            filtered=np.load(location/(label+'-filtered/beauty-rgba.npy'))
            assert np.array_equal(raw[:,:,3],filtered[:,:,3])
            for guide in ['albedo-rgb.npy','normal-rgb.npy']:
                assert np.array_equal(np.load(location/(label+'-raw')/guide),np.load(location/(label+'-filtered')/guide))
            color=display(location/(label+'.png'))
            images[mode].append(color);raws[mode].append(raw[:,:,:3])
            entry={'mode':mode,'spp':spp,'seed':seed,'refs':{}}
            for name,(reference,frame) in refs.items():
                entry['refs'][name]=dict(metrics(color,reference),edge=metrics(color,reference,edge),detail=metrics(color,reference,roi),raw_hdr_mse=float(np.mean((raw[:,:,:3].astype(np.float64)-frame[:,:,:3])**2)),filtered_hdr_mse=float(np.mean((filtered[:,:,:3].astype(np.float64)-frame[:,:,:3])**2)))
            if mode=='after':
                difference=abs(np.asarray(Image.open(root/(label+'.png')).convert('RGBA')).astype('int16')-encode(filtered).astype('int16'))
                assert difference.max()<=1 and (difference==0).mean()>.99
                entry.update(png_max_byte_difference=int(difference.max()),png_exact_fraction=float((difference==0).mean()))
            result['runs'].append(entry)
    group={'spp':spp,'modes':{}}
    for mode in ['before','after']:
        entries=[r for r in result['runs'] if r['spp']==spp and r['mode']==mode]
        g={'references':{},'seed_display_variance':float(np.var(np.stack(images[mode]),axis=0,ddof=1).mean()),'seed_raw_hdr_variance':float(np.var(np.stack(raws[mode]),axis=0,ddof=1).mean())}
        for name in refs:
            rr=[r['refs'][name] for r in entries]
            g['references'][name]={k:float(np.mean([r[k] for r in rr])) for k in ['psnr_db','ssim','raw_hdr_mse','filtered_hdr_mse']}
            for region in ['edge','detail']:
                g['references'][name][region+'_psnr_db']=float(np.mean([r[region]['psnr_db'] for r in rr]))
        group['modes'][mode]=g
    result['groups'].append(group)
    print(json.dumps(group,indent=2),flush=True)
result['assertions'].update(before_after_raw_alpha_bitexact_pairs=alpha_equal,denoise_preserves_raw_guides_and_alpha=True,actual_filtered_hdr_reproduces_png_max1byte_and99pct_exact=True)
result['reference_hdr_mean_shift']={k:float(np.mean(refs[k][1][:,:,:3])) for k in refs}
counts=[]
for spp in [16,64,256]:
 for seed in range(81,89):
  a=np.load(old/f'off-{spp}-{seed}-raw/beauty-rgba.npy')[:,:,3]
  b=np.load(root/f'off-{spp}-{seed}-raw/beauty-rgba.npy')[:,:,3]
  counts.append({'spp':spp,'seed':seed,'changed_pixels':int((a!=b).sum()),'max_alpha_change':float(np.max(abs(a-b))),'mean_alpha_change':float((b-a).mean())})
result['alpha_comparison']=counts
result['current_source_verification_after_runs']=[{'path':str(p),'sha256':hashlib.sha256(p.read_bytes()).hexdigest(),'bytes':p.stat().st_size} for p in [Path('arena/raytrace/target/asset-cache/nasa-cli.glb'),Path('/Volumes/App/Github/3d-demo-data/hdri/aristea_wreck_puresky_1k.hdr')]]
Path('/private/tmp/cell-raytrace-rt3c-quality-metrics.json').write_text(json.dumps(result,indent=2)+'\n')
