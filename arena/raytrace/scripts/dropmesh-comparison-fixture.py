"""Create a derived, reproducible GLB lighting/camera fixture from an export.

Preserves all source geometry/materials/textures. Adds only three standard glTF
emissive rectangles and a named camera. No Project writes or renderer shortcuts.
The input file remains byte-identical; the result is a separate QA artifact.
"""
from pathlib import Path
import argparse, hashlib, json, math, struct

parser = argparse.ArgumentParser()
parser.add_argument('--source', type=Path, required=True)
parser.add_argument('--out', type=Path, required=True)
parser.add_argument('--black-hdr', type=Path, required=True)
args = parser.parse_args()
assert args.source.resolve() != args.out.resolve()
assert not args.out.exists() and not args.black_hdr.exists()
raw = args.source.read_bytes()
assert raw[:4] == b'glTF' and struct.unpack_from('<I',raw,4)[0] == 2
length, kind = struct.unpack_from('<II',raw,12)
assert kind == 0x4e4f534a
j = json.loads(raw[20:20+length])
binary_start = 20+length
size, kind = struct.unpack_from('<II',raw,binary_start)
assert kind == 0x004e4942 and len(j['buffers']) == 1
data = bytearray(raw[binary_start+8:binary_start+8+size][:j['buffers'][0]['byteLength']])

def unit(v):
    n = math.sqrt(sum(x*x for x in v))
    return [x/n for x in v]
def cross(a,b):
    return [a[1]*b[2]-a[2]*b[1],a[2]*b[0]-a[0]*b[2],a[0]*b[1]-a[1]*b[0]]
def accessor(values, dtype, components):
    while len(data)%4: data.append(0)
    offset = len(data)
    for value in values:
        data.extend(struct.pack('<'+dtype*components,*value))
    view = len(j.setdefault('bufferViews',[]))
    j['bufferViews'].append({'buffer':0,'byteOffset':offset,'byteLength':len(data)-offset})
    index = len(j.setdefault('accessors',[]))
    record = {'bufferView':view,'componentType':5126 if dtype=='f' else 5123,
              'count':len(values),'type':'VEC3' if components==3 else 'SCALAR'}
    if components==3:
        record['min'] = [min(v[i] for v in values) for i in range(3)]
        record['max'] = [max(v[i] for v in values) for i in range(3)]
    j['accessors'].append(record)
    return index

scene = j['scenes'][j.get('scene',0)]
camera_node = len(j['nodes'])
camera = len(j.setdefault('cameras',[]))
j['cameras'].append({'name':'Cell-DropMesh comparison camera','type':'perspective',
                     'perspective':{'yfov':math.pi/4,'aspectRatio':1.,'znear':.01,'zfar':100.}})
j['nodes'].append({'name':'Cell-DropMesh comparison camera','camera':camera,'translation':[0.,1.35,6.5]})
scene['nodes'].append(camera_node)
lights = [('Key',[-4.,4.,2.],3.,3.,[1.,1.,1.]),
          ('Fill',[4.,3.,1.],3.,3.,[.7,.82,1.]),
          ('Rim',[0.,7.,-4.],4.,2.,[1.,.85,.7])]
for name, center, width, height, radiance in lights:
    normal = unit([-center[0],1.35-center[1],-center[2]])
    tangent = unit(cross([0.,1.,0.],normal))
    bitangent = cross(normal,tangent)
    positions = [[center[i]+sx*width*.5*tangent[i]+sy*height*.5*bitangent[i] for i in range(3)]
                 for sx,sy in [(-1,-1),(1,-1),(1,1),(-1,1)]]
    pos = accessor(positions,'f',3)
    norms = accessor([normal]*4,'f',3)
    indices = accessor([[i] for i in [0,1,2,0,2,3]],'H',1)
    material = len(j.setdefault('materials',[]))
    j['materials'].append({'name':f'Comparison {name}', 'emissiveFactor':radiance,
                          'pbrMetallicRoughness':{'baseColorFactor':[0.,0.,0.,1.],'metallicFactor':0.,'roughnessFactor':1.}})
    mesh = len(j['meshes'])
    j['meshes'].append({'name':f'Comparison {name}', 'primitives':[{'attributes':{'POSITION':pos,'NORMAL':norms},'indices':indices,'material':material}]})
    node = len(j['nodes'])
    j['nodes'].append({'name':f'Comparison {name}','mesh':mesh})
    scene['nodes'].append(node)
j['buffers'][0] = {'byteLength':len(data)}
encoded = json.dumps(j,separators=(',',':')).encode()
encoded += b' '*((-len(encoded))%4)
data += bytes((-len(data))%4)
output = b'glTF'+struct.pack('<II',2,12+8+len(encoded)+8+len(data))
output += struct.pack('<II',len(encoded),0x4e4f534a)+encoded
output += struct.pack('<II',len(data),0x004e4942)+data
args.out.write_bytes(output)
args.black_hdr.write_bytes(b'#?RADIANCE\nFORMAT=32-bit_rle_rgbe\n\n-Y 1 +X 1\n'+bytes(4))
assert args.source.read_bytes() == raw
print(json.dumps({'source_sha256':hashlib.sha256(raw).hexdigest(),'fixture_sha256':hashlib.sha256(output).hexdigest(),
                  'camera_node':camera_node,'camera':j['cameras'][camera],
                  'camera_world':[0.,1.35,6.5],'lighting':lights,'black_environment':str(args.black_hdr),
                  'scope':'source untouched; camera and physical emissive panels added to a separate QA GLB'},indent=2))
