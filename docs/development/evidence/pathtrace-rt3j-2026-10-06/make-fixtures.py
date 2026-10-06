import io,json,struct
from pathlib import Path
from PIL import Image
q=Path(__file__).resolve().parent
for name,cutoff,alpha in [('cutout',.6,[0,255,255,0]),('opaque-endpoint',1.,[255]*4)]:
 data=bytearray();views=[];accessors=[]
 def block(raw):
  data.extend(b'\0'*((-len(data))%4));offset=len(data);data.extend(raw);views.append({'buffer':0,'byteOffset':offset,'byteLength':len(raw)});return len(views)-1
 def accessor(values,kind,component=5126,fmt='f',bounds=None):
  flat=[x for v in values for x in v] if isinstance(values[0],list) else values
  a={'bufferView':block(struct.pack('<'+fmt*len(flat),*flat)),'componentType':component,'count':len(values),'type':kind}
  if bounds:a.update(min=bounds[0],max=bounds[1])
  accessors.append(a);return len(accessors)-1
 pos=accessor([[-.8,-.8,0],[.8,-.8,0],[.8,.8,0],[-.8,.8,0]],'VEC3',bounds=([-.8,-.8,0],[.8,.8,0]));n=accessor([[0,0,1]]*4,'VEC3');uv=accessor([[0,0],[256,0],[256,256],[0,256]],'VEC2');idx=accessor([0,1,2,0,2,3],'SCALAR',5123,'H')
 im=Image.new('RGBA',(2,2));im.putdata([(255,255,255,a) for a in alpha]);s=io.BytesIO();im.save(s,format='PNG');image=block(s.getvalue())
 d={'asset':{'version':'2.0','generator':'Cell numeric Mask QA'},'buffers':[{'byteLength':len(data)}],'bufferViews':views,'accessors':accessors,'images':[{'bufferView':image,'mimeType':'image/png'}],'samplers':[{'minFilter':9984,'magFilter':9728,'wrapS':10497,'wrapT':10497}],'textures':[{'sampler':0,'source':0}],'materials':[{'pbrMetallicRoughness':{'baseColorFactor':[0,0,0,1],'metallicFactor':1,'roughnessFactor':0,'baseColorTexture':{'index':0}},'emissiveFactor':[.125,.75,.25],'alphaMode':'MASK','alphaCutoff':cutoff}],'meshes':[{'primitives':[{'attributes':{'POSITION':pos,'NORMAL':n,'TEXCOORD_0':uv},'indices':idx,'material':0}]}],'nodes':[{'mesh':0},{'camera':0,'translation':[0,0,2]}],'cameras':[{'type':'orthographic','orthographic':{'xmag':1,'ymag':1,'znear':.1,'zfar':10}}],'scenes':[{'nodes':[0,1]}],'scene':0}
 js=json.dumps(d,separators=(',',':')).encode();js+=b' '*((-len(js))%4);data.extend(b'\0'*((-len(data))%4));out=struct.pack('<4sII',b'glTF',2,28+len(js)+len(data))+struct.pack('<I4s',len(js),b'JSON')+js+struct.pack('<I4s',len(data),b'BIN\0')+data;(q/(name+'.glb')).write_bytes(out)
(q/'black.hdr').write_bytes(b'#?RADIANCE\nFORMAT=32-bit_rle_rgbe\n\n-Y 1 +X 1\n'+b'\0'*4)
