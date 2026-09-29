#!/usr/bin/env python3
"""Rebuild the bounded teaching source; project import uses the public Command path."""
import json, struct, math
from pathlib import Path
out=Path(__file__).with_name('four-stroke-engine.glb')
binbuf=bytearray(); views=[]; accessors=[]
def accessor(data, kind, count, bounds=False):
    while len(binbuf)%4: binbuf.append(0)
    off=len(binbuf); binbuf.extend(struct.pack('<'+'f'*len(data),*data))
    view=len(views); views.append({'buffer':0,'byteOffset':off,'byteLength':len(data)*4})
    item={'bufferView':view,'componentType':5126,'count':count,'type':kind}
    if bounds:
        n={'SCALAR':1,'VEC3':3,'VEC4':4}[kind]
        item.update(min=[min(data[i::n]) for i in range(n)],max=[max(data[i::n]) for i in range(n)])
    accessors.append(item);return len(accessors)-1
materials=[]
for name,color in [('steel',[.38,.45,.55,1]),('piston',[.78,.82,.88,1]),('crank',[.95,.62,.16,1]),('intake',[.15,.76,.58,1]),('exhaust',[.96,.32,.28,1]),('rod',[.22,.6,.95,1])]:
    materials.append({'name':name,'pbrMetallicRoughness':{'baseColorFactor':color,'metallicFactor':.35,'roughnessFactor':.5},'doubleSided':False})
positions=[];normals=[]
faces=[([(-1,-1,1),(1,-1,1),(1,1,1),(-1,1,1)],(0,0,1)),([(-1,1,-1),(1,1,-1),(1,-1,-1),(-1,-1,-1)],(0,0,-1)),([(1,-1,-1),(1,1,-1),(1,1,1),(1,-1,1)],(1,0,0)),([(-1,-1,1),(-1,1,1),(-1,1,-1),(-1,-1,-1)],(-1,0,0)),([(-1,1,1),(1,1,1),(1,1,-1),(-1,1,-1)],(0,1,0)),([(-1,-1,-1),(1,-1,-1),(1,-1,1),(-1,-1,1)],(0,-1,0))]
for corners,normal in faces:
    for i in (0,1,2,0,2,3): positions.extend([x*.5 for x in corners[i]]);normals.extend(normal)
pos=accessor(positions,'VEC3',36,True);nor=accessor(normals,'VEC3',36)
meshes=[{'name':m['name'],'primitives':[{'attributes':{'POSITION':pos,'NORMAL':nor},'material':i}]} for i,m in enumerate(materials)]
nodes=[{'name':'Engine','children':[]}]
def node(name,mesh,t,scale):
    nodes.append({'name':name,'mesh':mesh,'translation':t,'scale':scale});nodes[0]['children'].append(len(nodes)-1);return len(nodes)-1
node('CylinderLeft',0,[-.8,2.5,0],[.18,2.3,.55]);node('CylinderRight',0,[.8,2.5,0],[.18,2.3,.55]);node('Head',0,[0,3.75,0],[1.85,.25,.6]);node('CrankcaseBase',0,[0,-.55,0],[2.1,.25,.75])
piston=node('Piston',1,[0,2.7,.08],[1.3,.35,.6]);rod=node('ConnectingRod',5,[0,1.1,.14],[.15,2.1,.15]);crank=node('Crankshaft',2,[0,0,0],[1.25,.18,.2]);pin=node('CrankPin',2,[.55,0,.2],[.2,.2,.15]);iv=node('IntakeValve',3,[-.38,3.65,.12],[.32,.18,.55]);ev=node('ExhaustValve',4,[.38,3.65,.12],[.32,.18,.55])
N=129;times=[8*i/(N-1) for i in range(N)];ti=accessor(times,'SCALAR',N,True);samplers=[];channels=[]
def channel(n,path,data,typ):
    output=accessor(data,typ,N);samplers.append({'input':ti,'output':output,'interpolation':'LINEAR'});channels.append({'sampler':len(samplers)-1,'target':{'node':n,'path':path}})
pt=[];rt=[];rr=[];rs=[];cq=[];cp=[];it=[];et=[]
for i in range(N):
    angle=4*math.pi*i/(N-1);y=2+.7*math.cos(angle);x=.55*math.sin(angle);cy=.55*math.cos(angle)
    pt.extend([0,y,.08]);cp.extend([x,cy,.2]);rt.extend([x/2,(y+cy)/2,.14]);length=math.hypot(x,y-cy);a=math.atan2(x,y-cy)
    rr.extend([0,0,math.sin(a/2),math.cos(a/2)]);rs.extend([.15,length,.15]);cq.extend([0,0,math.sin(angle/2),math.cos(angle/2)])
    phase=i/(N-1)*4;intake=.22*math.sin(math.pi*phase) if phase<1 else 0;exhaust=.22*math.sin(math.pi*(phase-3)) if 3<phase<4 else 0
    it.extend([-.38,3.65-intake,.12]);et.extend([.38,3.65-exhaust,.12])
channel(piston,'translation',pt,'VEC3');channel(pin,'translation',cp,'VEC3');channel(rod,'translation',rt,'VEC3');channel(rod,'rotation',rr,'VEC4');channel(rod,'scale',rs,'VEC3');channel(crank,'rotation',cq,'VEC4');channel(iv,'translation',it,'VEC3');channel(ev,'translation',et,'VEC3')
gltf={'asset':{'version':'2.0','generator':'Cell four-stroke reference source'},'scene':0,'scenes':[{'nodes':[0]}],'nodes':nodes,'meshes':meshes,'materials':materials,'animations':[{'name':'Cycle_720','samplers':samplers,'channels':channels}],'buffers':[{'byteLength':len(binbuf)}],'bufferViews':views,'accessors':accessors}
js=json.dumps(gltf,separators=(',',':')).encode();js+=b' ' *((-len(js))%4);binbuf+=b'\0' *((-len(binbuf))%4)
blob=struct.pack('<III',0x46546c67,2,12+8+len(js)+8+len(binbuf))+struct.pack('<II',len(js),0x4e4f534a)+js+struct.pack('<II',len(binbuf),0x004e4942)+binbuf
out.write_bytes(blob);print(out,len(blob),'bytes; Cycle_720 8 seconds; 129 samples; 10 parts')
