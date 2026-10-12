#!/usr/bin/env python3
"""Frozen f64 reference from exponential mixtures and the analytic HG CDF.

No Cell source is imported. Inputs are explicitly rounded to binary32 first;
outputs compare the production shader's free-flight weights, event identity,
phase cosine and unit direction. The checker never changes thresholds.
"""
import argparse, itertools, json, math, struct
from pathlib import Path
HERE = Path(__file__).parent

def f32(v): return struct.unpack('<f',struct.pack('<f',v))[0]
def reference(values):
    sigma=values[:3]; maximum=values[3]; albedo=values[4:7]; g=values[7]; u,v,h,p=values[8:]
    distance=-math.log1p(-v)/sigma[min(int(u*3),2)]
    collision=distance<maximum; travelled=min(distance,maximum)
    tr=[math.exp(-s*travelled) for s in sigma]
    density=sum(t*s if collision else t for t,s in zip(tr,sigma))/3
    weight=[t*s*a/density if collision else t/density for t,s,a in zip(tr,sigma,albedo)]
    mu=2*h-1 if g==0 else (1+g*g-((1-g*g)/(1-g+2*g*h))**2)/(2*g)
    return [travelled,*weight,mu,1 if collision else 0]

def generate():
    cases=[]
    for sigma,albedo,g,depth,channel,u in itertools.product([[1,1,1],[0.25,1,4],[10,0.1,2]],[[1,1,1],[0.8,0.4,0.1],[0,0,0]],[-0.9,-0.3,0,0.00001,0.5,0.9],[0.01,0.75,4],[0.125,0.5,0.875],[0,0.123,0.5,0.999]):
        phase=((len(cases)*0.6180339887498949)%1)
        values=list(map(f32,[*sigma,depth,*albedo,g,channel,u,phase,0.357]))
        cases.append(dict(input=values,expected=reference(values)))
    raw=struct.pack('<4I',len(cases),3,5,0)+b''.join(struct.pack('<12f',*v['input']) for v in cases)
    (HERE/'input.u32le').write_bytes(raw)
    header={'equations':'PBRT 3e section 15.2 exponential channel mixture; normalized HG analytic CDF','absolute_tolerance':3e-5,'relative_tolerance':3e-5}
    prefix=json.dumps(header,indent=2)[:-2]+',\n  \"cases\": [\n'
    (HERE/'reference.json').write_text(prefix+',\n'.join('    '+json.dumps(c,separators=(',',':')) for c in cases)+'\n  ]\n}\n')
    print(json.dumps({'cases':len(cases),'input_bytes':len(raw)}))

def check(path):
    ref=json.loads((HERE/'reference.json').read_text()); outcomes=[]
    for abi in ['Compact4','Extended8']:
        raw=(path/abi/'output-records.bin').read_bytes();assert len(raw)==len(ref['cases'])*80
        worst=0
        for i,case in enumerate(ref['cases']):
            row=struct.unpack_from('<20f',raw,i*80);actual=[*row[:4],row[6],row[7]]
            for a,e in zip(actual,case['expected']):
                assert math.isfinite(a)
                error=abs(a-e);worst=max(worst,error)
                assert error<=ref['absolute_tolerance']+ref['relative_tolerance']*abs(e),(abi,i,a,e,error)
            assert abs(sum(x*x for x in row[4:7])-1)<3e-5,(abi,i,'unit direction')
        outcomes.append(dict(abi=abi,cases=len(ref['cases']),maximum_absolute_error=worst))
    report=json.dumps(outcomes,indent=2)+'\n';(path/'independent-check.json').write_text(report);print(report,end='')
if __name__=='__main__':
    parser=argparse.ArgumentParser();parser.add_argument('--check',type=Path);args=parser.parse_args()
    check(args.check) if args.check else generate()
