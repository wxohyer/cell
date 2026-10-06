from pathlib import Path
import json, hashlib
import numpy as np
from PIL import Image
root=Path('/private/tmp/cell-raytrace-ca75-captures-20261006/rt3b-prefilter-quality')
old=Path('/private/tmp/cell-raytrace-ca75-captures-20261006/rt3a-guide-quality')
runs=json.loads(Path('/private/tmp/cell-raytrace-rt3b-quality-runs.json').read_text())
entries={r['label']:r for r in runs['runs']}
assert len(entries)==48 and all(r['exit_code']==0 for r in entries.values())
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
ref=display(old/'reference-1024.png');hdr_ref=np.load(old/'reference-1024-linear/beauty-rgba.npy').astype(np.float64)
alpha=hdr_ref[:,:,3];edge=(alpha>0)&(alpha<1)
edge[1:] |= np.abs(alpha[1:]-alpha[:-1])>1e-6
edge[:,1:] |= np.abs(alpha[:,1:]-alpha[:,:-1])>1e-6
roi=np.zeros_like(edge);roi[70:150,75:112]=True;roi[135:184,60:97]=True
def encode(frame):
    a=frame[:,:,3:4];p=frame[:,:,:3];fg=np.divide(p,a,out=np.zeros_like(p),where=a>0);x=np.maximum(fg,0)
    linear=np.clip((x*(2.51*x+.03))/(x*(2.43*x+.59)+.14),0,1)
    srgb=np.where(linear<=.0031308,12.92*linear,1.055*np.maximum(linear,0)**np.float32(1/2.4)-.055)
    return np.concatenate([np.clip(srgb*255+.5,0,255).astype('uint8'),np.clip(a*255+.5,0,255).astype('uint8')],axis=2)
result={'baseline':'f475d3e2','reference':'RT3a own RAW1024SPP seed701, no independent physical ground truth', 'display':'linear18%grey PNG composite then sRGB; SSIM7x7 uniform reflect C1=.01^2 C2=.03^2', 'roi':'mast x75..112/y70..150 and left suspension x60..97/y135..184 chosen from actual seed81 screenshot before metric computation; no fine text fixture', 'edge_pixels':int(edge.sum()),'groups':[],'runs':[]}
for spp in [16,64,256]:
    group={'spp':spp,'modes':{}}
    outputs={'off':[],'on':[]};linear={'off':[],'on':[]}
    for seed in range(81,89):
        raw=[]
        for mode in ['off','on']:
            label=f'{mode}-{spp}-{seed}';entry=entries[label];color=display(root/(label+'.png'))
            frame=np.load(root/(label+'-raw/beauty-rgba.npy'));filtered=np.load(root/(label+'-filtered/beauty-rgba.npy'))
            assert np.array_equal(filtered[:,:,3],frame[:,:,3])
            for guide in ['albedo-rgb.npy','normal-rgb.npy']:
                assert np.array_equal(np.load(root/(label+'-raw')/guide),np.load(root/(label+'-filtered')/guide))
            actual=np.asarray(Image.open(root/(label+'.png')).convert('RGBA'));difference=np.abs(actual.astype('int16')-encode(filtered).astype('int16'))
            assert difference.max()<=1 and (difference==0).mean()>.99
            if mode=='off':
                assert np.array_equal(frame,np.load(old/(f'after-{spp}-{seed}-linear/beauty-rgba.npy')))
                assert hashlib.sha256((root/(label+'.png')).read_bytes()).digest()==hashlib.sha256((old/(f'after-{spp}-{seed}.png')).read_bytes()).digest()
            m=metrics(color,ref);m.update(label=label,mode=mode,spp=spp,seed=seed,edge=metrics(color,ref,edge),detail=metrics(color,ref,roi),hdr_rgb_mse=float(np.mean((filtered[:,:,:3].astype(np.float64)-hdr_ref[:,:,:3])**2)),wall_seconds=entry['wall_seconds'],rss_bytes=entry['maximum_resident_set_size_bytes'],oidn=entry['oidn'],png_max_byte_difference=int(difference.max()),png_exact_fraction=float((difference==0).mean()))
            result['runs'].append(m);outputs[mode].append(color);linear[mode].append(filtered[:,:,:3]);raw.append(frame)
        assert np.array_equal(*raw)
        for guide in ['albedo-rgb.npy','normal-rgb.npy']:
            assert np.array_equal(np.load(root/(f'off-{spp}-{seed}-raw')/guide),np.load(root/(f'on-{spp}-{seed}-raw')/guide))
    for mode in ['off','on']:
        group['modes'][mode]={}
        ms=[m for m in result['runs'] if m['mode']==mode and m['spp']==spp]
        g=group['modes'][mode]
        for key in ['psnr_db','ssim','hdr_rgb_mse','wall_seconds','rss_bytes']:
            g[key+'_mean']=float(np.mean([m[key] for m in ms]));g[key+'_std']=float(np.std([m[key] for m in ms],ddof=1))
        for region in ['edge','detail']:g[region+'_psnr_db']=float(np.mean([m[region]['psnr_db'] for m in ms]))
        g['seed_display_variance']=float(np.mean(np.var(np.stack(outputs[mode]),axis=0,ddof=1)))
        g['seed_hdr_variance']=float(np.mean(np.var(np.stack(linear[mode]),axis=0,ddof=1)))
        g['auxiliary_seconds']=float(np.mean([m['oidn']['auxiliary_seconds'] for m in ms]));g['beauty_seconds']=float(np.mean([m['oidn']['beauty_seconds'] for m in ms]))
    result['groups'].append(group);print(json.dumps(group,indent=2),flush=True)
result['assertions']={'raw_off_on_bit_exact_pairs':24,'off_baseline_bit_exact_png_and_beauty':24,'immutable_raw_guides_and_alpha':True,'filtered_actual_HDR_reproduces_PNG_max1byte_and99pct_exact':True}
Path('/private/tmp/cell-raytrace-rt3b-quality-metrics.json').write_text(json.dumps(result,indent=2)+'\n')
