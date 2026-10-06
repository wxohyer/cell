from pathlib import Path
import json,subprocess,hashlib
import numpy as np
from PIL import Image
root=Path('/private/tmp/cell-raytrace-ca75-captures-20261006/rt3a-guide-quality')
worker=root/'oidn-linear-validation';worker.mkdir()
exe=Path('/Volumes/App/worktrees/ca75/Cell/arena/raytrace/target/oidn/oidn-2.5.1.arm64.macos/bin/oidnDenoise')
def write_pfm(path,a):
 a=np.asarray(a,dtype='<f4');path.write_bytes(f'PF\n{a.shape[1]} {a.shape[0]}\n-1.0\n'.encode()+np.flipud(a).tobytes())
def read_pfm(path):
 with path.open('rb') as f:
  assert f.readline()==b'PF\n';w,h=map(int,f.readline().split());scale=float(f.readline());assert scale<0
  a=np.frombuffer(f.read(),dtype='<f4').reshape(h,w,3)
 return np.flipud(a).copy()*abs(scale)
def encode_rgba(p,a):
 fg=np.divide(p,a,out=np.zeros_like(p),where=a>0);x=np.maximum(fg,0)
 linear=np.clip((x*(2.51*x+.03))/(x*(2.43*x+.59)+.14),0,1)
 srgb=np.where(linear<=.0031308,12.92*linear,1.055*np.maximum(linear,0)**np.float32(1/2.4)-.055)
 return np.concatenate([np.clip(srgb*255+.5,0,255).astype('uint8'),np.clip(a*255+.5,0,255).astype('uint8')],axis=2)
reference=np.load(root/'reference-1024-linear/beauty-rgba.npy').astype('float64')[:,:,:3]
result={'baseline':'aa32e9ec','scope':'Official OIDN2.5.1 CPU CLI reproduces Root worker inputs and validates against actual PNG before HDR metric','official_cli':str(exe),'official_cli_sha256':hashlib.sha256(exe.read_bytes()).hexdigest(),'hdr_reference':'raw1024SPP seed701,own implementation,variance comparison only','runs':[],'groups':[]}
for spp in [16,64,256]:
 for seed in range(81,89):
  for version in ['before','after']:
   label=f'{version}-{spp}-{seed}';source=root/(label+'-linear');frame=np.load(source/'beauty-rgba.npy');a=frame[:,:,3:4];c=np.divide(frame[:,:,:3],a,out=np.zeros_like(frame[:,:,:3]),where=a>0)
   albedo=np.load(source/'albedo-rgb.npy');normal=np.load(source/'normal-rgb.npy')
   if version=='after':
    albedo=np.clip(np.divide(albedo,a,out=np.zeros_like(albedo),where=a>0),0,1);normal=np.clip(np.divide(normal,a,out=np.zeros_like(normal),where=a>0),-1,1)
   directory=worker/label;directory.mkdir()
   for name,data in [('color',c),('albedo',albedo),('normal',normal)]:write_pfm(directory/(name+'.pfm'),data)
   out=directory/'output.pfm';command=[str(exe),'--device','cpu','--threads','8','--hdr',str(directory/'color.pfm'),'--alb',str(directory/'albedo.pfm'),'--nrm',str(directory/'normal.pfm'),'--output',str(out),'--quality','high']
   p=subprocess.run(command,capture_output=True,text=True)
   entry={'label':label,'version':version,'spp':spp,'seed':seed,'command':command,'exit_code':p.returncode,'stdout':p.stdout,'stderr':p.stderr}
   result['runs'].append(entry)
   if p.returncode:raise RuntimeError(p.stderr+p.stdout)
   hdr=np.maximum(read_pfm(out),0)*a
   actual=np.asarray(Image.open(root/(label+'.png')).convert('RGBA'));encoded=encode_rgba(hdr,a);diff=np.abs(actual.astype('int16')-encoded.astype('int16'))
   entry.update(png_max_byte_difference=int(diff.max()),png_mean_byte_difference=float(diff.mean()),png_exact_fraction=float((diff==0).mean()),denoised_hdr_rgb_mse=float(np.mean((hdr.astype('float64')-reference)**2)))
   assert entry['png_max_byte_difference']<=1 and entry['png_exact_fraction']>.99,entry
for spp in [16,64,256]:
 group={'spp':spp}
 for version in ['before','after']:
  values=[r['denoised_hdr_rgb_mse'] for r in result['runs'] if r['spp']==spp and r['version']==version]
  group[version+'_mean_hdr_rgb_mse']=float(np.mean(values));group[version+'_std_hdr_rgb_mse']=float(np.std(values,ddof=1))
 result['groups'].append(group);print(group,flush=True)
Path('/private/tmp/cell-raytrace-rt3a-hdr-quality.json').write_text(json.dumps(result,indent=2)+'\n')
print('All 48 official SDK outputs reproduce real CLI PNGs within one byte and >99% exact.',flush=True)
