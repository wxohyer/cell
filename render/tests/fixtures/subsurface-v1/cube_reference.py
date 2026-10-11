#!/usr/bin/env python3
"""Independent analog random walk in an analytic cube, no Cell intersections.

Uses absorption roulette per real collision, independently per wavelength.
Cell instead uses RGB channel-mixture weighted free flight. The independently
computed escape probability under unit radiance is the comparison target.
The boundary has IOR=1, so no Fresnel or ray-offset interpretation is needed.
"""
import argparse, json, math, random, time
from pathlib import Path

def escape(albedo,meanfree,g,samples,seed):
    rng=random.Random(seed); escaped=0; collisions=0; cutoff=0
    for _ in range(samples):
        p=[rng.uniform(-.125,.125),rng.uniform(-.125,.125),1.]
        d=[0.,0.,-1.]
        for bounce in range(30):
            boundary=min(((1 if axis>0 else -1)-pos)/axis for pos,axis in zip(p,d) if axis!=0)
            length=-math.log1p(-rng.random())*meanfree
            if length>=boundary: escaped+=1;break
            collisions+=1
            if rng.random()>=albedo:break
            p=[pos+length*axis for pos,axis in zip(p,d)]
            u=rng.random();mu=2*u-1 if g==0 else (1+g*g-((1-g*g)/(1-g+2*g*u))**2)/(2*g)
            phi=rng.uniform(0,2*math.pi);r=math.sqrt(max(0,1-mu*mu))
            # Independent Gram-Schmidt frame with a different helper axis.
            helper=[1.,0.,0.] if abs(d[0])<.8 else [0.,1.,0.]
            dot=sum(x*y for x,y in zip(helper,d));x=[a-dot*b for a,b in zip(helper,d)];norm=math.sqrt(sum(a*a for a in x));x=[a/norm for a in x]
            y=[d[1]*x[2]-d[2]*x[1],d[2]*x[0]-d[0]*x[2],d[0]*x[1]-d[1]*x[0]]
            d=[mu*w+r*(math.cos(phi)*a+math.sin(phi)*b) for w,a,b in zip(d,x,y)]
        else:cutoff+=1
    prob=escaped/samples
    return dict(mean=prob,standard_error=math.sqrt(prob*(1-prob)/samples),escaped=escaped,cutoff=cutoff,collisions=collisions,samples=samples)

if __name__=='__main__':
    p=argparse.ArgumentParser();p.add_argument('--output',type=Path,required=True);p.add_argument('--samples',type=int,default=100000);args=p.parse_args()
    start=time.time();results={}
    for case,albedo,radius,g in [('white',[1]*3,[1]*3,0),('absorb',[0]*3,[1,2,4],0),('scatter',[.9,.7,.4],[1]*3,0),('forward',[.9,.7,.4],[1]*3,.7),('backward',[.9,.7,.4],[1]*3,-.7)]:
        results[case]=[escape(a,r,g,args.samples,77123+c) for c,(a,r) in enumerate(zip(albedo,radius))]
    results['mixed']=[dict(mean=.5*(r['mean']+a),standard_error=.5*r['standard_error']) for r,a in zip(results['scatter'],[.9,.7,.4])]
    report=dict(method='independent per-channel analog absorption roulette, analytic axis-aligned cube, index1 boundary',max_events=30,seconds=time.time()-start,cases=results)
    args.output.write_text(json.dumps(report,indent=2)+'\n');print(json.dumps(report,indent=2))
