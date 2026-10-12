#!/usr/bin/env python3
"""Independent f64 PBRT/Walter radiance convention oracle. No Cell shader import.
Eta always n_target/n_current; wo is in current medium and face normal is +Z.
"""
import math, struct, json, hashlib, pathlib
PI=math.pi; BINS=1<<24

def dot(a,b): return sum(x*y for x,y in zip(a,b))
def add(a,b): return tuple(x+y for x,y in zip(a,b))
def mul(a,k): return tuple(x*k for x in a)
def norm(v):
 d=math.sqrt(dot(v,v));return tuple(x/d for x in v) if d else (0.,0.,0.)
def cross(a,b): return (a[1]*b[2]-a[2]*b[1],a[2]*b[0]-a[0]*b[2],a[0]*b[1]-a[1]*b[0])
def f32(x): return struct.unpack('<f',struct.pack('<f',x))[0]
def cosine_dir(c,phi=0.): return (math.sqrt(max(0.,1.-c*c))*math.cos(phi),math.sqrt(max(0.,1.-c*c))*math.sin(phi),c)

def fresnel(eta,c):
 c=min(1.,max(0.,c))
 if eta==1.: return (0.,1.,c,False)
 st2=max(0.,1.-c*c)/(eta*eta)
 if st2>=1.: return (1.,0.,0.,True)
 ct=math.sqrt(max(0.,1.-st2));ds=c+eta*ct;dp=eta*c+ct
 R=.5*((c-eta*ct)**2/ds**2+(eta*c-ct)**2/dp**2)
 T=2.*eta*c*ct*(1./ds**2+1./dp**2)
 return R,T,ct,False

def reflect(wo,h): return add(mul(wo,-1.),mul(h,2.*dot(wo,h)))
def refract(wo,h,eta):
 c=dot(wo,h);R,T,ct,tir=fresnel(eta,c)
 if tir:return None
 return add(mul(wo,-1./eta),mul(h,c/eta-ct))
def D(h,alpha):
 if h[2]<=0.:return 0.
 d=max(0.,1.-h[2]*h[2])+alpha*alpha*h[2]*h[2]
 return alpha*alpha/(PI*d*d)
def lam(mu,alpha):
 mu=abs(mu)
 if mu==0.: return math.inf
 return .5*(math.sqrt(1.+alpha*alpha*max(0.,1./(mu*mu)-1.))-1.)
def G1(v,alpha):return 1./(1.+lam(v[2],alpha))
def G2(wo,wi,alpha):return 1./(1.+lam(wo[2],alpha)+lam(wi[2],alpha))
def qreflect(R,T):
 if R<=0.:return 0.
 if T<=0.:return 1.
 return min(BINS-1,max(1,math.floor((R/(R+T))*BINS+.5)))/BINS

def vndf_pdf(wo,h,alpha):
 if wo[2]<=0. or dot(wo,h)<=0.:return 0.
 return D(h,alpha)*G1(wo,alpha)*dot(wo,h)/wo[2]

def evaluate(wo,wi,eta,alpha):
 """(f_radiance, actual u24 mixed pdf); angular function only, no deltas."""
 if wo[2]<=0. or wi[2]==0. or eta==1.:return (0.,0.)
 reflection=wi[2]>0.
 h=norm(add(wo,wi) if reflection else add(wo,mul(wi,eta)))
 if h[2]<0.:h=mul(h,-1.)
 a=dot(wo,h);b=dot(wi,h)
 if a<=0. or (reflection and b<=0.) or (not reflection and b>=0.):return (0.,0.)
 R,T,ct,tir=fresnel(eta,a);qR=qreflect(R,T)
 if reflection:
  return R*D(h,alpha)*G2(wo,wi,alpha)/(4.*abs(wo[2]*wi[2])),vndf_pdf(wo,h,alpha)/(4.*abs(a))*qR
 if tir:return (0.,0.)
 den=b+a/eta
 if den==0.:return (0.,0.)
 jac=abs(b)/(den*den)
 f=T*D(h,alpha)*G2(wo,wi,alpha)*abs(a*b/(wo[2]*wi[2]*den*den))/(eta*eta)
 return f,vndf_pdf(wo,h,alpha)*jac*(1.-qR)

def sample_h(wo,alpha,u,v):
 """Heitz 2018 stretched visible-normal disk construction, full VNDF."""
 vh=norm((alpha*wo[0],alpha*wo[1],wo[2]));lensq=vh[0]**2+vh[1]**2
 t1=(-vh[1]/math.sqrt(lensq),vh[0]/math.sqrt(lensq),0.) if lensq>0. else (1.,0.,0.)
 t2=cross(vh,t1);r=math.sqrt(u);phi=2.*PI*v
 x=r*math.cos(phi);y=r*math.sin(phi);s=.5*(1.+vh[2]);y=(1.-s)*math.sqrt(max(0.,1.-x*x))+s*y
 nh=add(add(mul(t1,x),mul(t2,y)),mul(vh,math.sqrt(max(0.,1.-x*x-y*y))))
 return norm((alpha*nh[0],alpha*nh[1],max(0.,nh[2])))

def sample(wo,eta,alpha,u,v,event,delta=False):
 if eta==1.:
  return {'direction':mul(wo,-1.),'weight':1.,'pdf':1.,'delta':True,'event':'transmission','eta_scale':1.}
 h=(0.,0.,1.) if delta else sample_h(wo,alpha,u,v)
 R,T,ct,tir=fresnel(eta,dot(wo,h));qR=qreflect(R,T);reflection=event<qR
 wi=reflect(wo,h) if reflection else refract(wo,h,eta)
 if wi is None or (reflection and wi[2]<=0.) or (not reflection and wi[2]>=0.):
  return {'event':'null','direction':wi or (0.,0.,0.),'weight':0.,'pdf':0.,'delta':delta,'eta_scale':1.}
 q=qR if reflection else 1.-qR
 if delta:
  weight=(R if reflection else T/(eta*eta))/q;pdf=q
 else:
  f,pdf=evaluate(wo,wi,eta,alpha);weight=f*abs(wi[2])/pdf
 return {'event':'reflection' if reflection else 'transmission','direction':wi,'weight':weight,'pdf':pdf,'delta':delta,'eta_scale':1. if reflection else eta*eta,'physical_R':R,'physical_T':T,'actual_qR':qR}

def reverse_bits(k,bits=16):
 o=0
 for i in range(bits):o=(o<<1)|((k>>i)&1)
 return o/(1<<bits)
def energy(wo,eta,alpha,n=8192):
 """Reduced-radiance energy R + eta² T; positive direct VNDF estimator."""
 sr=st=0.;nullr=nullt=0
 for j in range(n):
  h=sample_h(wo,alpha,(j+.5)/n,reverse_bits(j));R,T,ct,tir=fresnel(eta,dot(wo,h))
  wr=reflect(wo,h);wt=refract(wo,h,eta)
  if wr[2]>0.:sr+=R*G2(wo,wr,alpha)/G1(wo,alpha)
  else:nullr+=1
  if wt is not None and wt[2]<0.:st+=T*G2(wo,wt,alpha)/G1(wo,alpha)
  else:nullt+=1
 return {'R':sr/n,'eta2_T_radiance':st/n,'reduced_sum':(sr+st)/n,'null_reflect':nullr,'null_transmit':nullt,'samples':n}

def generate(root):
 cases=[];reciprocity=[];fresnel_cases=[];samples=[];energies=[]
 for eta in (f32(1./1.5),1.,1.5,2.4):
  critical=math.sqrt(max(0.,1.-eta*eta)) if eta<1. else None
  cosines=[0.,2**-12,.2,.75,1.]
  if critical is not None:cosines += [critical-2**-12,critical,critical+2**-12]
  for mu in cosines:
   R,T,ct,tir=fresnel(eta,mu);fresnel_cases.append({'eta':eta,'mu':mu,'R':R,'T':T,'ct':ct,'tir':tir})
  for mu in (1.,.75,.2):
   wo=norm(tuple(f32(x) for x in cosine_dir(mu)))
   for rough in (.1,.4,.8):
    alpha=f32(rough*rough)
    for u,v in ((.01,.1),(.35,.3),(.82,.7)):
     h=sample_h(wo,alpha,u,v)
     for wi in (reflect(wo,h),refract(wo,h,eta)):
      if wi is None:continue
      wi=norm(tuple(f32(x) for x in wi));f,pdf=evaluate(wo,wi,eta,alpha)
      case={'eta':eta,'roughness':rough,'alpha':alpha,'wo':wo,'wi':wi,'f':f,'pdf':pdf};cases.append(case)
      if f>0.:
       if wi[2]<0.:
        # rotate reverse frame 180deg about X so new current direction faces +Z.
        rev=lambda w:(w[0],-w[1],-w[2]);fr,pr=evaluate(rev(wi),rev(wo),1./eta,alpha);expected=fr/(eta*eta)
       else:fr,pr=evaluate(wi,wo,eta,alpha);expected=fr
       reciprocity.append(abs(f-expected)/max(f,expected,1e-300))
    for k,(u,v,sel) in enumerate(((.05,.125,0.),(.25,.5,.999),(.75,.875,.5))):
     s=sample(wo,eta,alpha,u,v,sel);samples.append({'eta':eta,'roughness':rough,'alpha':alpha,'wo':wo,'u':u,'v':v,'selector':sel,'delta':False,'expected':s})
   energies.append({'eta':eta,'mu':mu,'alpha':.16,**energy(wo,eta,.16)}) if eta!=1. else None
 for eta in (f32(1./1.5),1.,1.5,2.4):
  for mu in (.2,.8,1.):
   for sel in (0.,.999):
    wo=cosine_dir(mu);samples.append({'eta':eta,'roughness':0.,'alpha':0.,'wo':wo,'u':.1,'v':.2,'selector':sel,'delta':True,'expected':sample(wo,eta,0.,.1,.2,sel,True)})
 selfcheck={'point_rows':len(cases),'sample_rows':len(samples),'fresnel_rows':len(fresnel_cases),'max_reciprocity_relative':max(reciprocity),'max_fresnel_sum_residual':max(abs(x['R']+x['T']-1.) for x in fresnel_cases),'max_reduced_energy':max(x['reduced_sum'] for x in energies),'scopes':'CPU independent mathematical reference only; no GPU or Cycles parity claim'}
 assert selfcheck['max_reciprocity_relative']<1e-10,selfcheck
 assert selfcheck['max_fresnel_sum_residual']<1e-12,selfcheck
 assert selfcheck['max_reduced_energy']<=1.+1e-12,selfcheck
 for name,data in [('points.json',cases),('samples.json',samples),('fresnel.json',fresnel_cases),('energy.json',energies),('selfcheck.json',selfcheck)]:
  (root/name).write_text(json.dumps(data,indent=2,allow_nan=False)+'\n')
 print(json.dumps(selfcheck,indent=2))

if __name__=='__main__':generate(pathlib.Path(__file__).resolve().parent)
