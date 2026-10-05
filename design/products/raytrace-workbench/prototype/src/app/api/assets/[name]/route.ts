import { readFile, stat } from 'node:fs/promises';
import path from 'node:path';
export const runtime='nodejs';
const cellRoot=path.resolve(/* turbopackIgnore: true */ process.cwd(),'../../../..');
const sources:Record<string,{file:string;mime:string}>={
  'draco_wasm_wrapper.js':{file:path.join(process.cwd(),'node_modules/three/examples/jsm/libs/draco/gltf/draco_wasm_wrapper.js'),mime:'text/javascript'},
  'draco_decoder.wasm':{file:path.join(process.cwd(),'node_modules/three/examples/jsm/libs/draco/gltf/draco_decoder.wasm'),mime:'application/wasm'},
  'draco_decoder.js':{file:path.join(process.cwd(),'node_modules/three/examples/jsm/libs/draco/gltf/draco_decoder.js'),mime:'text/javascript'},
  'rover.glb':{file:path.join(cellRoot,'arena/raytrace/target/asset-cache/nasa-cli.glb'),mime:'model/gltf-binary'},
  'ingenuity.glb':{file:'/Volumes/App/Github/3d-demo-data/models/nasa-m2020/Ingenuity.glb',mime:'model/gltf-binary'},
  'bathroom.glb':{file:'/Volumes/App/Github/3d-demo-data/models/pathtracing-bathroom/modernbathroom.glb',mime:'model/gltf-binary'},
  'veach.glb':{file:'/Volumes/App/Github/3d-demo-data/models/bitterli-rendering-resources/veach-bidir-room.glb',mime:'model/gltf-binary'},
  'studio.hdr':{file:'/Volumes/App/Github/3d-demo-data/hdri/studio_small_09_2k.hdr',mime:'application/octet-stream'},
  'aristea.hdr':{file:'/Volumes/App/Github/3d-demo-data/hdri/aristea_wreck_puresky_1k.hdr',mime:'application/octet-stream'},
  'rover-preview.png':{file:path.join(cellRoot,'arena/raytrace/captures/oct04/rover-guided.png'),mime:'image/png'},
};
export async function GET(_request:Request,{params}:{params:Promise<{name:string}>}) {
  const {name}=await params;const source=sources[name];
  if(!source)return new Response('Unknown preview asset',{status:404});
  try {
    const info=await stat(source.file);
    if(info.size>80*1024*1024)return new Response('Preview asset exceeds budget',{status:413});
    const bytes=await readFile(source.file);
    return new Response(new Uint8Array(bytes),{headers:{'Content-Type':source.mime,'Cache-Control':'private, max-age=3600','X-Content-Type-Options':'nosniff'}});
  } catch {return new Response('Local sample unavailable',{status:404});}
}
