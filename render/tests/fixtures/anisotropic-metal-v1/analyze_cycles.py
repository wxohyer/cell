"""Analyze scene-linear matched-plane Cycles reference without equating MS models.
Usage: python analyze_cycles.py CYCLES_DIR CELL_SUMMARY OUTPUT_JSON
NumPy is supplied by the Codex workspace runtime.
"""
from pathlib import Path
import sys, json, math, hashlib, statistics
import numpy as np
root=Path(sys.argv[1]);cell=json.loads(Path(sys.argv[2]).read_text());meta=json.loads((root/'completed.json').read_text());outputs=meta['outputs']
assert len(outputs)==54 and meta['settings']['device']=='CPU' and meta['settings']['threads']==2
assert not meta['settings']['denoise'] and not meta['settings']['adaptive'] and meta['settings']['clamp']==0
assert meta['build_hash']=='fbe6228777e7' and meta['scene_linear']=='Linear Rec.709'
files=[]
for p in sorted(root.glob('*/*')):
 if p.suffix in ('.exr','.blend','.json','.f32le'):files.append({'path':str(p.relative_to(root)),'bytes':p.stat().st_size,'sha256':hashlib.sha256(p.read_bytes()).hexdigest()})
for o in outputs:
 exr=Path(o['path']);raw=exr.with_suffix('.f32le');data=raw.read_bytes();assert hashlib.sha256(data).hexdigest()==o['sha256'];px=np.frombuffer(data,dtype='<f4').reshape(16,16,4);assert np.isfinite(px).all()and (px>=0).all()and (px[:,:,3]==1).all();assert o['loaded_colorspace']=='Linear Rec.709';assert np.allclose(px[:,:,:3].mean(axis=(0,1),dtype=np.float64),o['mean_rgb'],rtol=0,atol=1e-12)
def axes(p):
 alpha=p['roughness_runtime']**2;aspect=1+p['anisotropy_runtime'];return alpha/aspect,alpha*aspect
def area_ss(p,n):
 q,w=np.polynomial.legendre.leggauss(n);q=(q+1)/2;w=w/2;x=.3+1.2*q[:,None];y=-.4+q[None,:];r2=x*x+y*y+1;norm=np.sqrt(r2);wi=np.stack(np.broadcast_arrays(x/norm,y/norm,1/norm),axis=-1)
 t=np.array(p['tangent_world']);t=t/np.linalg.norm(t);b=np.array([-t[1],t[0],0]);theta=p['rotation_Cycles_turns']*2*math.pi;t,b=t*math.cos(theta)+b*math.sin(theta),b*math.cos(theta)-t*math.sin(theta)
 local=np.stack((wi@t,wi@b,wi[:,:,2]),axis=-1);h=local+np.array([0,0,1]);h/=np.linalg.norm(h,axis=-1,keepdims=True);ax,ay=axes(p);D=1/(math.pi*ax*ay*((h[:,:,0]/ax)**2+(h[:,:,1]/ay)**2+h[:,:,2]**2)**2)
 mu=local[:,:,2];g1=2*mu/(mu+np.sqrt(mu*mu+(ax*local[:,:,0])**2+(ay*local[:,:,1])**2));f=D*g1/(4*mu)
 return float(np.sum(1.2*w[:,None]*w[None,:]*f/(r2*r2)))
def furnace_ss(p,n=384,m=1536):
 q,w=np.polynomial.legendre.leggauss(n);theta=(q+1)*math.pi/4;weight=w/2*math.pi*np.sin(theta)*np.cos(theta);phi=2*math.pi*(np.arange(m)+.5)/m;radius=np.tan(theta)[:,None];ax,ay=axes(p);h=np.stack(np.broadcast_arrays(ax*radius*np.cos(phi),ay*radius*np.sin(phi),np.ones((n,m))),axis=-1);h/=np.linalg.norm(h,axis=-1,keepdims=True);wi=2*h*h[:,:,2,None]-np.array([0,0,1]);mu=wi[:,:,2];g1=np.where(mu>0,2*mu/(mu+np.sqrt(mu*mu+(ax*wi[:,:,0])**2+(ay*wi[:,:,1])**2)),0)
 return float(np.sum(weight[:,None]*g1/m))
def stats(v):
 avg=statistics.mean(v);sem=statistics.stdev(v)/math.sqrt(len(v));return avg,sem
rows=[]
for name in ['identity0','identity45','identity90','authored_y','negative_handedness','mirrored_x','nonuniform','fallback_local_x']:
 record=next(o for o in outputs if o['case']==name and o['distribution']=='GGX' and not o['furnace']);a=area_ss(record,96);b=area_ss(record,192);assert abs(a-b)<1e-5
 cellrow=next(r for r in cell['jobs']['rows']if r['abi']=='Compact4'and r['emitter']and r['depth']==2 and r['case']==name)
 row={'case':name,'independent_single_scatter_target':b,'quadrature_96_to_192_delta':abs(a-b),'cell_full_ms_mean':cellrow['mean'],'cell_full_ms_target':cellrow['target'],'models':{}}
 for dist in ['GGX','MULTI_GGX']:
  v=[o['mean_rgb'][0]for o in outputs if o['case']==name and o['distribution']==dist and not o['furnace']];mean,sem=stats(v);row['models'][dist]={'seed_means':v,'mean':mean,'sem':sem,'difference_from_Cell_full_MS':mean-cellrow['mean']}
  if dist=='GGX':row['models'][dist]['difference_from_independent_SS']=mean-b
 rows.append(row)
# Explicitly calibrate the node's exported tangent: the former unlinked-input run
# was near-isotropic despite authored node defaults and is kept as failed evidence.
r={r['case']:r for r in rows};assert r['identity0']['models']['GGX']['mean']>4*r['identity90']['models']['GGX']['mean'];assert abs(r['identity90']['models']['GGX']['mean']-r['authored_y']['models']['GGX']['mean'])<1e-5;assert abs(r['negative_handedness']['models']['GGX']['mean']-r['mirrored_x']['models']['GGX']['mean'])<1e-4
record=next(o for o in outputs if o['furnace']);furnace={'independent_single_scatter_target':furnace_ss(record),'cycles':{},'Cell_full_MS':cell['jobs']['furnace']}
for dist in ['GGX','MULTI_GGX']:
 v=[o['mean_rgb'][0]for o in outputs if o['furnace']and o['distribution']==dist];mean,sem=stats(v);furnace['cycles'][dist]={'seed_means':v,'mean':mean,'sem':sem,'difference_from_unit_energy':mean-1}
result={'kind':'matched_plane_reference_diagnostic','cycles_version':meta['version'],'cycles_build_hash':meta['build_hash'],'settings':meta['settings'],'alpha_axes':meta['axes_contract'],'matched_geometry_camera':True,'linked_tangent_calibration_passed':True,'rows':rows,'furnace':furnace,'max_cycles_GGX_SS_absolute_error':max(abs(r['models']['GGX']['difference_from_independent_SS'])for r in rows),'scope':'Orthographic normal-facing plane: correlated and uncorrelated G2 have the same SS limit at wo=N. Full Cell MS and Cycles energy_scale are distinct models; diagnostics are not pixel-equivalence assertions. Sphere/oblique camera and full visual matrix remain separate.','manifest':files,'input_sha256':{'cycles_completed':hashlib.sha256((root/'completed.json').read_bytes()).hexdigest(),'Cell_summary':hashlib.sha256(Path(sys.argv[2]).read_bytes()).hexdigest(),'analyzer':hashlib.sha256(Path(__file__).read_bytes()).hexdigest()}}
Path(sys.argv[3]).write_text(json.dumps(result,indent=2)+'\n');print(json.dumps({'raw_files_verified':len(outputs),'GGX_SS_max_error':result['max_cycles_GGX_SS_absolute_error'],'furnace':furnace['cycles'],'independent_furnace_SS':furnace['independent_single_scatter_target']}))
