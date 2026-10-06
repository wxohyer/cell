#!/usr/bin/env python3
import struct,json,math,io
from pathlib import Path
from PIL import Image
q=Path('/Volumes/App/Cell-RT3i-QA');blob=bytearray();views=[];accessors=[]
def add(data):
 while len(blob)%4:blob.append(0)
 start=len(blob);blob.extend(data);views.append({'buffer':0,'byteOffset':start,'byteLength':len(data)});return len(views)-1
def attr(values,ty,component=5126,fmt='f',bounds=None):
 flat=[x for v in values for x in v] if isinstance(values[0],(list,tuple)) else values
 a={'bufferView':add(struct.pack('<'+fmt*len(flat),*flat)),'componentType':component,'count':len(values),'type':ty}
 if bounds:a.update(min=bounds[0],max=bounds[1])
 accessors.append(a);return len(accessors)-1
pos=attr([[-4,-4,0],[4,-4,0],[4,4,0],[-4,4,0]],'VEC3',bounds=([-4,-4,0],[4,4,0]));norm=attr([[0,0,1]]*4,'VEC3');tan=attr([[1,0,0,1]]*4,'VEC4');uv=attr([[0,0],[128,0],[128,128],[0,128]],'VEC2');ind=attr([0,1,2,0,2,3],'SCALAR',5123,'H')
img=Image.new('RGBA',(16,16));img.putdata([(230,128,204,255) if (x+y)%2==0 else (25,127,204,255) for y in range(16) for x in range(16)]);buf=io.BytesIO();img.save(buf,format='PNG');image=add(buf.getvalue())
base={'asset':{'version':'2.0','generator':'Cell normal filtering QA; generated numeric fixture'},'bufferViews':views,'accessors':accessors,'images':[{'bufferView':image,'mimeType':'image/png'}],'textures':[{'sampler':0,'source':0}],'materials':[{'pbrMetallicRoughness':{'baseColorFactor':[1,1,1,1],'metallicFactor':1,'roughnessFactor':0},'normalTexture':{'index':0,'scale':1}}],'meshes':[{'primitives':[{'attributes':{'POSITION':pos,'NORMAL':norm,'TANGENT':tan,'TEXCOORD_0':uv},'indices':ind,'material':0}]}],'nodes':[{'mesh':0},{'camera':0,'translation':[0,0,2],'name':'normal filter QA camera'}],'cameras':[{'type':'orthographic','orthographic':{'xmag':1,'ymag':1,'znear':0.1,'zfar':100}}],'scenes':[{'nodes':[0,1]}],'scene':0}
for name,sampler in [('normal-mips',{'magFilter':9728,'minFilter':9987,'wrapS':10497,'wrapT':10497}),('normal-point',{'magFilter':9728,'minFilter':9728,'wrapS':10497,'wrapT':10497})]:
 d=dict(base,samplers=[sampler],buffers=[{'byteLength':len(blob)}]);js=json.dumps(d,separators=(',',':')).encode();js+=b' '*((-len(js))%4);bb=bytes(blob)+b'\0'*((-len(blob))%4);out=struct.pack('<4sII',b'glTF',2,12+8+len(js)+8+len(bb))+struct.pack('<I4s',len(js),b'JSON')+js+struct.pack('<I4s',len(bb),b'BIN\0')+bb;(q/(name+'.glb')).write_bytes(out)
# Radiance RGBE 16x8 equirectangular; uncompressed old-format scanlines.
pixels=[]
for y in range(8):
 for x in range(16):
  theta=(y+.5)*math.pi/8;phi=((x+.5)/16-.5)*math.tau;v=4 if math.sin(theta)*math.sin(phi)>.75 else .1
  m,e=math.frexp(v);c=int(m*256);pixels.extend([c,c,c,e+128])
(q/'peaked.hdr').write_bytes(b'#?RADIANCE\nFORMAT=32-bit_rle_rgbe\n\n-Y 8 +X 16\n'+bytes(pixels))
