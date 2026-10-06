#!/usr/bin/env python3
import json,struct,io,math
from pathlib import Path
from PIL import Image
q=Path('/Volumes/App/Cell-RT3i-QA');b=(q/'normal-mips.glb').read_bytes();l=struct.unpack_from('<I',b,12)[0];doc=json.loads(b[20:20+l]);binstart=20+l+8;raw=b[binstart:];view=doc['bufferViews'][doc['images'][0]['bufferView']];start=view['byteOffset']
for name,amplitude,roughness in [('moderate',.5,.25),('gentle',.2,.25)]:
 img=Image.new('RGBA',(16,16));z=int(round((math.sqrt(1-amplitude**2)+1)*127.5));plus=int(round((amplitude+1)*127.5));minus=255-plus
 img.putdata([(plus,128,z,255) if (x+y)%2==0 else (minus,127,z,255) for y in range(16) for x in range(16)]);f=io.BytesIO();img.save(f,format='PNG');data=f.getvalue();payload=raw[:start]+data
 for filtering,minfilter in [('mips',9987),('point',9728)]:
  d=json.loads(json.dumps(doc));d['bufferViews'][d['images'][0]['bufferView']]['byteLength']=len(data);d['buffers'][0]['byteLength']=len(payload);d['materials'][0]['pbrMetallicRoughness']['roughnessFactor']=roughness;d['samplers'][0]['minFilter']=minfilter
  js=json.dumps(d,separators=(',',':')).encode();js+=b' '*((-len(js))%4);p=payload+b'\0'*((-len(payload))%4);out=struct.pack('<4sII',b'glTF',2,12+8+len(js)+8+len(p))+struct.pack('<I4s',len(js),b'JSON')+js+struct.pack('<I4s',len(p),b'BIN\0')+p;(q/(name+'-'+filtering+'.glb')).write_bytes(out)
