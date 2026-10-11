#!/usr/bin/env python3
import struct,pathlib,json,math,hashlib,sys,shutil
sys.dont_write_bytecode=True
import argparse
source=pathlib.Path(__file__).resolve().parent
import independent_reference as o
parser=argparse.ArgumentParser();parser.add_argument('--out',type=pathlib.Path,required=True);args=parser.parse_args()
r=args.out.resolve()
if not r.is_relative_to('/Volumes/App/codex'):raise SystemExit('output must be under /Volumes/App/codex')
r.mkdir(parents=True,exist_ok=False)
MAGIC=0x534F0001
DELTA=o.f32(.000014142135624)
def bits(f):return struct.unpack('<I',struct.pack('<f',f))[0]
def vec(v):return tuple(o.f32(x) for x in v)
def delta(a,e):return a<=DELTA or e==1.
def eval_local(a,e,wo,wi):return (0.,0.) if delta(a,e) else o.evaluate(wo,wi,e,a)
rows=[]
# All uniforms exactly belong to uint24/BINS domain. Selectors intentionally away
# from Fresnel thresholds; bins are independently checked separately.
for a in (0.,DELTA,.01,.04,.16,.64,1.):
 for e in (.25,o.f32(2./3.),1.,1.5,4.,o.f32(1.-2**-10),o.f32(1.+2**-10)):
  for mu in (1.,.75,.2):
   wo=vec(o.cosine_dir(mu));u=o.f32(.125);v=o.f32(.375)
   h=(0.,0.,1.) if delta(a,e) else o.sample_h(wo,a,u,v)
   possible=[vec(o.reflect(wo,h))]
   trans=o.refract(wo,h,e)
   if trans is not None:possible.append(vec(trans))
   # Independent opposite azimuth and no-support tangent cover evaluations
   possible += [vec(o.cosine_dir(.35,1.1)),(1.,0.,0.)]
   for j,wi in enumerate(possible):
    selector=(0,(1<<24)-1,1<<23)[j%3]
    rows.append({'name':f'a{a}-e{e}-m{mu}-p{j}','alpha':o.f32(a),'eta':o.f32(e),'wo':wo,'wi':wi,'selector':selector,'u':(u,v),'delta':delta(a,e)})
# Distinct VNDF uniforms exercise oblique microfacet TIR/nulls and both events.
for a,e,mu in ((.16,1.5,.75),(.64,o.f32(2/3),.2),(1.,4.,.2),(.04,.25,.75)):
 for ub,vb in ((0,0),(1,1),(1<<22,1<<23),((1<<24)-1,1<<21),(1<<23,(1<<24)-1)):
  for selector in (0,1<<23,(1<<24)-1):
   rows.append({'name':f'vndf-{a}-{e}-{mu}-{ub}-{vb}-{selector}','alpha':o.f32(a),'eta':o.f32(e),'wo':vec(o.cosine_dir(mu)),'wi':vec(o.cosine_dir(.4,2.)),'selector':selector,'u':(ub/(1<<24),vb/(1<<24)),'delta':delta(a,e)})
# Macro critical angle margin is fixed before capture, not adjusted to hardware.
e=o.f32(2./3.);crit=math.sqrt(1.-e*e)
for mu in (crit-2**-10,crit+2**-10):
 for sel in (0,(1<<24)-1):
  rows.append({'name':f'critical-margin-{mu}-{sel}','alpha':0.,'eta':e,'wo':vec(o.cosine_dir(mu)),'wi':(0.,0.,-1.),'selector':sel,'u':(.125,.375),'delta':True})
ref=[];words=[len(rows),3,5,MAGIC]
for row in rows:
 a,e,wo,wi,u,sel=[row[k] for k in ('alpha','eta','wo','wi','u','selector')]
 words += [bits(a),bits(e),sel,bits(u[0]),*[bits(x) for x in wo],bits(u[1]),*[bits(x) for x in wi],0]
 f,pdf=eval_local(a,e,wo,wi);R,T,ct,tir=o.fresnel(e,wo[2]);s=o.sample(wo,e,a,*u,sel/(1<<24),delta(a,e))
 # geometric null returns flags associated with selected event in producer
 h=(0.,0.,1.) if delta(a,e) else o.sample_h(wo,a,*u)
 sR,sT,_,_=o.fresnel(e,o.dot(wo,h));bins=int(round(o.qreflect(sR,sT)*(1<<24)))
 sf,sp=eval_local(a,e,wo,s['direction'])
 ref.append({'name':row['name'],'eval':[f,pdf],'macro_F':[R,T],'sample':s,'sample_bins_f64':bins,'selected_transmitted':sel>=bins,'sample_eval':[sf,sp]})
(r/'input.u32le').write_bytes(struct.pack('<'+'I'*len(words),*words))
(r/'matrix.json').write_text(json.dumps(rows,indent=2)+'\n');(r/'reference.json').write_text(json.dumps(ref,indent=2,allow_nan=False)+'\n')
# Freeze independent implementation inside this codec; no mutable import at check.
shutil.copyfile(source/'independent_reference.py',r/'independent_reference.py')
(r/'gates.json').write_text(json.dumps({'inherits':'original pre-capture gates recorded in this fixture; numerical limits unchanged','relative':1/2048,'absolute':1e-8,'direction_absolute':2**-15,'zero_exact':True,'delta_alpha_threshold_f32':DELTA,'bins_vs_f64_absolute':2,'bin_scope':'actual f32 Fresnel PMF may differ from f64 round by 2 bins; physical weights use recorded actual bins, and selector-vs-actual-bins must agree exactly','critical_cosine_margin':2**-10,'codec_magic':MAGIC,'input_vec4_u32':3,'output_vec4_u32':5,'fault_expected':0,'rows':len(rows)},indent=2)+'\n')
print(json.dumps({'rows':len(rows),'input_sha256':hashlib.sha256((r/'input.u32le').read_bytes()).hexdigest(),'magic':hex(MAGIC)},indent=2))
