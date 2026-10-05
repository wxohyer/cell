'use client';
import { useEffect, useRef, useState } from 'react';
import * as T from 'three';
import { OrbitControls } from 'three/addons/controls/OrbitControls.js';
import { GLTFLoader } from 'three/addons/loaders/GLTFLoader.js';
import { DRACOLoader } from 'three/addons/loaders/DRACOLoader.js';
import { RGBELoader } from 'three/addons/loaders/RGBELoader.js';
import { MeshoptDecoder } from 'three/addons/libs/meshopt_decoder.module.js';
import { RectAreaLightUniformsLib } from 'three/addons/lights/RectAreaLightUniformsLib.js';
import { GroundedSkybox } from 'three/addons/objects/GroundedSkybox.js';
import type { PreviewConfig } from '@/data/presets';

type World={renderer:T.WebGLRenderer;scene:T.Scene;camera:T.PerspectiveCamera;controls:OrbitControls;
  model:T.Group;stage:T.Group;lights:T.Group;grid:T.GridHelper;env?:T.Texture;sky?:GroundedSkybox;
  originalMaterials:Map<T.Mesh,T.Material|T.Material[]>;override?:T.MeshPhysicalMaterial;disposed:boolean};
function disposeGroup(group:T.Group, originals?:Iterable<T.Material|T.Material[]>){
  const geometries=new Set<T.BufferGeometry>(),materials=new Set<T.Material>(),textures=new Set<T.Texture>();
  for(const original of originals??[])(Array.isArray(original)?original:[original]).forEach(m=>materials.add(m));
  group.traverse(obj=>{if(obj instanceof T.Mesh){geometries.add(obj.geometry);(Array.isArray(obj.material)?obj.material:[obj.material]).forEach(m=>materials.add(m));}else if(obj instanceof T.DirectionalLight)obj.shadow.dispose();});
  for(const material of materials)for(const value of Object.values(material))if(value instanceof T.Texture)textures.add(value);
  const bitmaps=new Set<ImageBitmap>();
  textures.forEach(texture=>{if(typeof ImageBitmap!=='undefined'&&texture.image instanceof ImageBitmap)bitmaps.add(texture.image);texture.dispose();});
  bitmaps.forEach(image=>image.close());geometries.forEach(g=>g.dispose());materials.forEach(m=>m.dispose());group.clear();
}
function supportModel(w:World,c:PreviewConfig){const heights:Record<string,number>={'round-pedestal':.2,'square-pedestal':.2,'halo-stage':.17,'tiered-pedestal':.31,'stepped-pedestal':.42};w.model.position.y=(heights[c.stage]??0)*c.stageScale-(c.model==='ball'?.19:.21);}
export type CameraSnapshot={position:number[];target:number[];up:number[];fov:number;label:string};
function surface(c:PreviewConfig){
  const p=c.material;
  return new T.MeshPhysicalMaterial({color:p.color,metalness:p.metalness,roughness:p.roughness,
    ior:p.ior,transmission:p.transmission,thickness:p.thickness,attenuationColor:p.preset==='tinted'?new T.Color('#267d79'):new T.Color('#ffffff'),
    attenuationDistance:p.preset==='tinted'?1.8:Infinity,clearcoat:p.coat,clearcoatRoughness:p.coatRoughness,
    anisotropy:p.anisotropy,sheen:p.sheen,sheenColor:new T.Color(p.color),sheenRoughness:.5,
    iridescence:p.iridescence,iridescenceIOR:1.3,iridescenceThicknessRange:[100,600],
    emissive:new T.Color(p.color),emissiveIntensity:p.emission,opacity:p.opacity,transparent:p.opacity<1});
}
function primitiveBall(material:T.Material){
  const group=new T.Group();
  const ball=new T.Mesh(new T.SphereGeometry(.73,96,64),material);ball.position.y=1.05;ball.castShadow=true;group.add(ball);
  const band=new T.Mesh(new T.TorusGeometry(.705,.025,12,96),material);band.position.y=1.05;band.rotation.x=.65;band.rotation.y=.5;group.add(band);
  const foot=new T.Mesh(new T.CylinderGeometry(.48,.58,.14,64),material);foot.position.y=.26;foot.castShadow=true;group.add(foot);
  group.traverse(o=>{if(o instanceof T.Mesh)o.receiveShadow=true;});return group;
}
function stageMesh(geo:T.BufferGeometry,material:T.Material,x=0,y=0,z=0){
  const m=new T.Mesh(geo,material);m.position.set(x,y,z);m.receiveShadow=true;m.castShadow=true;return m;
}
function constructStage(c:PreviewConfig){
  const group=new T.Group();if(c.stage==='none')return group;
  const mat=new T.MeshStandardMaterial({color:c.stageColor,roughness:.78,metalness:0,side:T.DoubleSide});
  const floor=()=>{const m=stageMesh(new T.PlaneGeometry(12,12),mat,0,-.01,0);m.rotation.x=-Math.PI/2;group.add(m);};
  const cylinder=(radius:number,height:number,y:number)=>group.add(stageMesh(new T.CylinderGeometry(radius,radius,height,80),mat,0,y,0));
  const box=(size:number,height:number,y:number)=>group.add(stageMesh(new T.BoxGeometry(size,height,size),mat,0,y,0));
  switch(c.stage){
    case 'cyclorama':{
      const positions:number[]=[],indices:number[]=[];const profile:T.Vector2[]=[];
      profile.push(new T.Vector2(4,0),new T.Vector2(-2,0));
      for(let i=1;i<=20;i++){const a=(i/20)*Math.PI/2;profile.push(new T.Vector2(-2-Math.sin(a),1-Math.cos(a)));}
      profile.push(new T.Vector2(-3,5));
      profile.forEach(p=>positions.push(-6,p.y-.01,p.x,6,p.y-.01,p.x));
      for(let i=0;i<profile.length-1;i++){const a=i*2;indices.push(a,a+1,a+2,a+1,a+3,a+2);}
      const geo=new T.BufferGeometry();geo.setAttribute('position',new T.Float32BufferAttribute(positions,3));geo.setIndex(indices);geo.computeVertexNormals();group.add(stageMesh(geo,mat));break;
    }
    case 'corner-studio':floor();group.add(stageMesh(new T.BoxGeometry(7,4,.08),mat,0,2,-2.5));group.add(stageMesh(new T.BoxGeometry(.08,4,7),mat,-3,2,.5));break;
    case 'arch-niche':{
      floor();group.add(stageMesh(new T.BoxGeometry(5,4,.08),mat,0,2,-2.2));
      const arch=stageMesh(new T.TorusGeometry(1.8,.24,12,80,Math.PI),mat,0,1.6,-1.8);group.add(arch);
      group.add(stageMesh(new T.BoxGeometry(.48,1.6,.5),mat,-1.8,.8,-1.8));group.add(stageMesh(new T.BoxGeometry(.48,1.6,.5),mat,1.8,.8,-1.8));break;
    }
    case 'halo-stage':floor();cylinder(1.15,.18,.08);group.add(stageMesh(new T.TorusGeometry(1.45,.06,12,96),new T.MeshStandardMaterial({color:'#a2b4c7',metalness:.55,roughness:.25}),0,1.5,-1.3));break;
    case 'round-pedestal':floor();cylinder(1.18,.2,.1);break;
    case 'square-pedestal':floor();box(2.3,.2,.1);break;
    case 'tiered-pedestal':floor();cylinder(1.25,.16,.08);cylinder(.98,.15,.235);break;
    case 'stepped-pedestal':floor();box(2.5,.14,.07);box(2.05,.14,.21);box(1.65,.14,.35);break;
  }
  group.scale.setScalar(c.stageScale);group.rotation.y=T.MathUtils.degToRad(c.stageRotation);return group;
}
function createRig(c:PreviewConfig){
  const group=new T.Group();if(!c.studioEnabled)return group;
  type LightTuple=[number,number,number,number,string,number,number];
  const configurations:Record<string,LightTuple[]>={
    softbox:[[3,4,3,16,'#fff2e2',3,4],[-3,2,2,6,'#dce9ff',3,3],[1,4,-3,12,'#fff8ec',1,3]],
    clamshell:[[0,4,3,14,'#ffffff',4,3],[0,.2,3,7,'#dce9ff',3,1],[-3,3,-2,7,'#fff8ec',2,3]],
    product:[[3,3,1,18,'#ffffff',.7,4],[-3,3,1,16,'#dce9ff',.7,4],[0,5,0,7,'#ffffff',3,2],[0,2,-4,5,'#ffffff',3,2]],
    highKey:[[3,4,3,16,'#ffffff',4,4],[-3,4,3,16,'#ffffff',4,4],[0,4,-4,12,'#ffffff',4,4],[0,5,0,9,'#ffffff',3,3]],
    dramatic:[[3,3,1,18,'#ffd2a0',.6,3],[-2,3,-2,22,'#aacaff',.5,4],[0,3,3,1,'#ffffff',3,3]],
    rembrandt:[[3,4,2,20,'#ffedd5',2,3],[-3,2,2,3,'#b9d4ff',3,3],[0,3,-3,6,'#ffffff',1,3]],
    split:[[4,3,0,22,'#ffffff',1,3],[-3,2,1,1.5,'#dce9ff',2,2],[0,3,-3,8,'#dce9ff',1,3]],
    daylight:[[-3,4,2,16,'#eef4ff',5,5],[3,2,1,4,'#ffe2bd',3,3],[0,4,-3,3,'#ffffff',3,2]],
  };
  configurations[c.rig].forEach(([x,y,z,power,color,w,h],index)=>{const light=c.rig==='daylight'&&index===0?new T.DirectionalLight(color,1):new T.RectAreaLight(color,power,w,h);light.position.set(x,y,z);light.lookAt(0,.8,0);group.add(light);});
  if(!c.shadowHelper)return group;
  const key=new T.DirectionalLight('#fff5e8',.35);key.name='实时阴影辅助光';key.position.set(3,5,3);key.castShadow=true;
  key.shadow.mapSize.set(2048,2048);Object.assign(key.shadow.camera,{left:-6,right:6,top:6,bottom:-6,near:.1,far:25});key.shadow.bias=-.0002;key.shadow.normalBias=.015;group.add(key);
  return group;
}
export default function PreviewViewport({config,view,fitToken,onStatus,onGeometry,onCamera}:{config:PreviewConfig;view:string;fitToken:number;onStatus:(text:string)=>void;onGeometry:(triangles:number)=>void;onCamera:(snapshot:CameraSnapshot)=>void}){
  const host=useRef<HTMLDivElement>(null),world=useRef<World|null>(null),current=useRef(config);
  const [error,setError]=useState(''),[envVersion,setEnvVersion]=useState(0);current.current=config;
  const reportGeometry=(object:T.Object3D)=>{let count=0;object.traverse(o=>{if(o instanceof T.Mesh)count+=(o.geometry.index?.count??o.geometry.getAttribute('position')?.count??0)/3;});onGeometry(Math.floor(count));};
  useEffect(()=>{
    if(!host.current)return;let renderer:T.WebGLRenderer;
    try{renderer=new T.WebGLRenderer({antialias:true,alpha:true,preserveDrawingBuffer:true});}catch{setError('当前浏览器无法创建 3D 预览，请启用硬件加速。');return;}
    RectAreaLightUniformsLib.init();renderer.setPixelRatio(Math.min(window.devicePixelRatio,2));renderer.outputColorSpace=T.SRGBColorSpace;
    renderer.toneMapping=T.AgXToneMapping;renderer.shadowMap.enabled=true;renderer.shadowMap.type=T.PCFSoftShadowMap;
    host.current.appendChild(renderer.domElement);renderer.domElement.tabIndex=0;renderer.domElement.setAttribute('aria-label','3D 视口，可拖动旋转、滚轮缩放');
    const scene=new T.Scene(),camera=new T.PerspectiveCamera(40,1,.03,100);camera.position.set(3.5,2.5,4.7);
    const controls=new OrbitControls(camera,renderer.domElement);controls.target.set(0,.85,0);controls.enableDamping=true;controls.minDistance=1;controls.maxDistance=22;controls.update();
    controls.addEventListener('end',()=>onCamera({position:camera.position.toArray(),target:controls.target.toArray(),up:camera.up.toArray(),fov:camera.fov,label:'custom'}));
    const grid=new T.GridHelper(12,24,'#77899e','#465061');grid.position.y=.003;scene.add(grid);
    const w:World={renderer,scene,camera,controls,model:new T.Group(),stage:new T.Group(),lights:new T.Group(),grid,originalMaterials:new Map(),disposed:false};world.current=w;
    scene.add(w.model,w.stage,w.lights);scene.background=new T.Color('#343b46');scene.add(new T.HemisphereLight('#eaf3ff','#151921',.18));
    const resize=new ResizeObserver(entries=>{const r=entries[0].contentRect;if(r.width<2||r.height<2)return;renderer.setSize(r.width,r.height);camera.aspect=r.width/r.height;camera.updateProjectionMatrix();});resize.observe(host.current);
    let frame=0;const render=()=>{if(w.disposed)return;controls.update();renderer.render(scene,camera);frame=requestAnimationFrame(render);};render();
    return()=>{w.disposed=true;cancelAnimationFrame(frame);resize.disconnect();controls.dispose();disposeGroup(w.model,w.originalMaterials.values());disposeGroup(w.stage);disposeGroup(w.lights);if(w.sky){w.sky.geometry.dispose();(w.sky.material as T.Material).dispose();}w.env?.dispose();w.override?.dispose();grid.geometry.dispose();(grid.material as T.Material).dispose();renderer.dispose();renderer.domElement.remove();world.current=null;};
  },[]);
  useEffect(()=>{
    const w=world.current;if(!w)return;let active=true;
    onStatus(config.model==='ball'?'实时预览':'正在读取本机模型…');
    disposeGroup(w.model,w.originalMaterials.values());w.originalMaterials.clear();w.override?.dispose();w.override=surface(config);setError('');
    if(config.model==='ball'){
      const object=primitiveBall(w.override);w.model.add(object);supportModel(w,config);reportGeometry(object);onStatus('实时预览 · 内置材质球');
      return()=>{active=false;};
    }
    const draco=new DRACOLoader();draco.setDecoderPath('/api/assets/');draco.setWorkerLimit(1);
    const loader=new GLTFLoader();loader.setMeshoptDecoder(MeshoptDecoder);loader.setDRACOLoader(draco);
    loader.loadAsync(`/api/assets/${config.model}.glb`).then(gltf=>{
      if(!active||w.disposed){disposeGroup(gltf.scene);return;}
      const object=gltf.scene;const bounds=new T.Box3().setFromObject(object),size=bounds.getSize(new T.Vector3()),center=bounds.getCenter(new T.Vector3());
      const scale=2.5/Math.max(size.x,size.y,size.z);object.scale.multiplyScalar(scale);object.position.sub(center.multiplyScalar(scale));
      object.position.y+=size.y*scale/2+.21;
      object.traverse(o=>{if(o instanceof T.Mesh){o.castShadow=true;o.receiveShadow=true;w.originalMaterials.set(o,o.material);if(current.current.overrideMaterial)o.material=w.override!;}});
      w.model.add(object);supportModel(w,current.current);reportGeometry(object);onStatus(`实时预览 · ${config.model==='bathroom'||config.model==='veach'?'本机场景':'本机模型'}`);
    }).catch(()=>{if(active){setError('这个本机样本暂时无法预览。可返回材质球继续设计操作。');onStatus('模型预览失败');}});
    return()=>{active=false;draco.dispose();};
  },[config.model]);
  useEffect(()=>{const w=world.current;if(!w)return;disposeGroup(w.stage);w.stage.add(constructStage(config));supportModel(w,config);},[config.stage,config.stageColor,config.stageScale,config.stageRotation]);
  useEffect(()=>{const w=world.current;if(!w)return;disposeGroup(w.lights);w.lights.add(createRig(config));},[config.rig,config.studioEnabled,config.shadowHelper]);
  useEffect(()=>{
    const w=world.current;if(!w)return;let active=true;
    new RGBELoader().loadAsync(`/api/assets/${config.env}.hdr`).then(texture=>{
      if(!active||w.disposed){texture.dispose();return;}texture.mapping=T.EquirectangularReflectionMapping;w.env?.dispose();w.env=texture;
      w.scene.environment=current.current.envEnabled?texture:null;
      w.scene.background=current.current.showBackground&&current.current.background==='environment'?texture:current.current.background==='transparent'?null:new T.Color('#343b46');setEnvVersion(n=>n+1);
    }).catch(()=>{if(active)onStatus('环境加载失败，工作室灯组仍可预览');});return()=>{active=false;};
  },[config.env]);
  useEffect(()=>{
    const w=world.current;if(!w)return;
    w.scene.environment=config.envEnabled?w.env??null:null;w.scene.environmentIntensity=config.envIntensity;
    w.scene.environmentRotation.y=T.MathUtils.degToRad(config.envRotation);w.scene.backgroundRotation.y=T.MathUtils.degToRad(config.envRotation);
    w.scene.backgroundIntensity=config.envIntensity;w.scene.background=config.showBackground&&config.background==='environment'?w.env??new T.Color('#343b46'):config.background==='transparent'?null:new T.Color('#343b46');
    if(w.sky){w.scene.remove(w.sky);w.sky.geometry.dispose();(w.sky.material as T.Material).dispose();w.sky=undefined;}
    if(config.grounded&&config.showBackground&&config.background==='environment'&&w.env){w.sky=new GroundedSkybox(w.env,4,18);w.sky.position.y=4;w.sky.rotation.y=T.MathUtils.degToRad(config.envRotation);(w.sky.material as T.MeshBasicMaterial).color.setScalar(config.envIntensity);w.scene.add(w.sky);w.scene.background=null;}
  },[config.envEnabled,config.envIntensity,config.envRotation,config.showBackground,config.background,config.grounded,envVersion]);
  useEffect(()=>{
    const w=world.current;if(!w)return;const next=surface(config);const previous=w.override;w.override=next;
    w.model.traverse(o=>{if(o instanceof T.Mesh){if(config.model==='ball'||config.overrideMaterial)o.material=next;else if(w.originalMaterials.has(o))o.material=w.originalMaterials.get(o)!;}});previous?.dispose();
  },[config.material,config.overrideMaterial]);
  useEffect(()=>{const w=world.current;if(!w)return;w.model.visible=config.modelVisible;w.grid.visible=config.grid;w.renderer.toneMappingExposure=Math.pow(2,config.exposure);w.camera.fov=config.fov;w.camera.updateProjectionMatrix();},[config.modelVisible,config.grid,config.exposure,config.fov]);
  useEffect(()=>{
    const w=world.current;if(!w)return;const viewpoints:Record<string,[number,number,number]>={front:[0,1,5.5],back:[0,1,-5.5],left:[-5.5,1,0],right:[5.5,1,0],top:[.001,6,0],iso:[3.5,2.5,4.7]};
    w.controls.target.set(0,.85,0);w.camera.position.set(...(viewpoints[view]??viewpoints.iso));w.controls.update();onCamera({position:w.camera.position.toArray(),target:w.controls.target.toArray(),up:w.camera.up.toArray(),fov:w.camera.fov,label:view});
  },[view,fitToken,config.model]);
  return <div className="absolute inset-0 viewport-checker"><div ref={host} className="absolute inset-0"/>{error&&<div role="alert" className="viewport-error">{error}</div>}</div>;
}
