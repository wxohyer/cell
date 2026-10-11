"""Controlled Cycles diagnostic: exact Cell receiver/emitter mesh and orthographic patch.
Glossy anisotropy input is remapped to the same alpha axes. Correlated Smith and
Cycles Multi-GGX compensation differ; absolute image equality is not asserted.
"""
import bpy, json, math, hashlib, struct, datetime, os
from pathlib import Path
from mathutils import Vector
root=Path(os.environ['CELL_ANISOTROPY_CYCLES_OUTPUT']);root.mkdir(parents=True,exist_ok=True)
assert bpy.app.build_hash.decode() == 'fbe6228777e7', 'reference source must match installed Cycles build'
config=Path(os.environ['OCIO']);assert 'scene_linear: Linear Rec.709' in config.read_text()
bpy.ops.wm.read_factory_settings(use_empty=True)
s=bpy.context.scene;s.render.engine='CYCLES';c=s.cycles;c.device='CPU';c.samples=1024;c.use_adaptive_sampling=False;c.use_denoising=False;c.max_bounces=8;c.glossy_bounces=8;c.diffuse_bounces=8;c.transmission_bounces=0;c.volume_bounces=0;c.transparent_max_bounces=8;c.sample_clamp_direct=0;c.sample_clamp_indirect=0;c.blur_glossy=0;c.pixel_filter_type='BOX';c.filter_width=1
s.render.threads_mode='FIXED';s.render.threads=2;s.render.resolution_x=16;s.render.resolution_y=16;s.render.resolution_percentage=100;s.render.image_settings.file_format='OPEN_EXR';s.render.image_settings.color_depth='32';s.render.image_settings.exr_codec='NONE';s.render.image_settings.color_mode='RGBA';s.view_settings.view_transform='Standard';s.view_settings.exposure=0;s.view_settings.gamma=1
positions=[[-2,-2,0],[2,-2,0],[2,2,0],[-2,2,0]];indices=[0,1,2,0,2,3]
def mesh(name,vs,faces):
 m=bpy.data.meshes.new(name);m.from_pydata(vs,[],faces);m.update();o=bpy.data.objects.new(name,m);s.collection.objects.link(o);return o
receiver=mesh('exact_Cell_receiver',positions,[indices[i:i+3]for i in range(0,len(indices),3)])
emitter=mesh('exact_Cell_emitter',[[.3,-.4,1],[.3,.6,1],[1.5,.6,1],[1.5,-.4,1]],[(0,1,2),(0,2,3)])
em=bpy.data.materials.new('unit_emission');em.use_nodes=True;em.node_tree.nodes.clear();en=em.node_tree.nodes.new('ShaderNodeEmission');en.inputs['Color'].default_value=(1,1,1,1);en.inputs['Strength'].default_value=1;eo=em.node_tree.nodes.new('ShaderNodeOutputMaterial');em.node_tree.links.new(en.outputs[0],eo.inputs['Surface']);emitter.data.materials.append(em)
mat=bpy.data.materials.new('controlled_Glossy');mat.use_nodes=True;nodes=mat.node_tree.nodes;nodes.clear();out=nodes.new('ShaderNodeOutputMaterial');gloss=nodes.new('ShaderNodeBsdfAnisotropic');mat.node_tree.links.new(gloss.outputs['BSDF'],out.inputs['Surface']);receiver.data.materials.append(mat)
tangent_node=nodes.new('ShaderNodeCombineXYZ');mat.node_tree.links.new(tangent_node.outputs['Vector'],gloss.inputs['Tangent'])
gloss.inputs['Color'].default_value=(1,1,1,1);gloss.inputs['Roughness'].default_value=.35
aspect=math.sqrt(1-.9*.75);gloss.inputs['Anisotropy'].default_value=aspect-1
world=bpy.data.worlds.new('controlled_world');world.use_nodes=True;s.world=world;bg=world.node_tree.nodes.get('Background');bg.inputs['Color'].default_value=(1,1,1,1);bg.inputs['Strength'].default_value=0
camdata=bpy.data.cameras.new('exact_Cell_camera');camdata.type='ORTHO';camdata.ortho_scale=.0002;camdata.clip_start=.01;camdata.clip_end=100;cam=bpy.data.objects.new('exact_Cell_camera',camdata);s.collection.objects.link(cam);cam.location=(0,0,.5);cam.rotation_euler=Vector((0,0,-1)).to_track_quat('-Z','Y').to_euler();s.camera=cam
cases=[('identity0',(1,0,0,1),(1,1,1),0),('identity45',(1,0,0,1),(1,1,1),math.pi/4),('identity90',(1,0,0,1),(1,1,1),math.pi/2),('authored_y',(0,1,0,1),(1,1,1),0),('negative_handedness',(1,0,0,-1),(1,1,1),math.pi/4),('mirrored_x',(1,0,0,1),(-1,1,1),math.pi/4),('nonuniform',(2**-.5,2**-.5,0,1),(2,.5,1),.3),('fallback_local_x',(1,0,0,1),(1,1,1),0)]
meta={'started_utc':datetime.datetime.now(datetime.timezone.utc).isoformat(),'version':bpy.app.version_string,'build_hash':bpy.app.build_hash.decode(),'binary_sha256':hashlib.sha256(Path(bpy.app.binary_path).read_bytes()).hexdigest(),'script_sha256':hashlib.sha256(Path(__file__).read_bytes()).hexdigest(),'source_test_sha256':hashlib.sha256((Path(__file__).resolve().parents[4]/'render/tests/pathtrace_anisotropy_jobs.rs').read_bytes()).hexdigest(),'OCIO_sha256':hashlib.sha256(config.read_bytes()).hexdigest(),'scene_linear':'Linear Rec.709','source_manifest_sha256':hashlib.sha256(Path(__file__).with_name('cycles-primary.json').read_bytes()).hexdigest(),'tangent_binding':'linked CombineXYZ constant world tangent; unlinked default is not an exported tangent socket','node':gloss.bl_idname,'axes_contract':{'Cell_roughness':.35,'Cell_strength':.75,'alpha_x':.35**2/aspect,'alpha_y':.35**2*aspect,'Cycles_Glossy_anisotropy':aspect-1,'mapping':'negative input a=aspect-1 => alpha_x=r²/(1+a), alpha_y=r²*(1+a)','Fresnel':'GGX default none; MULTI_GGX fresnel_constant RGB1','Smith':'Cycles correlated; Cell uncorrelated','MS':'Cycles energy_scale; Cell directional separable'},'geometry':{'positions':positions,'indices':indices,'receiver_normal':[0,0,1],'emitter_positions':[list(v.co) for v in emitter.data.vertices],'emitter_radiance':[1,1,1]},'camera':{'position':[0,0,.5],'target':[0,0,0],'up':[0,1,0],'orthographic_half_height':.0001},'settings':{'samples':1024,'seeds':[11,37,101],'size':[16,16],'device':'CPU','threads':2,'denoise':False,'adaptive':False,'clamp':0},'outputs':[]}
(root/'started.json').write_text(json.dumps(meta,indent=2)+'\n')
for name,t,scale,theta in cases:
 theta=struct.unpack('<f',struct.pack('<f',theta))[0]
 receiver.scale=scale;tw=Vector((t[0]*scale[0],t[1]*scale[1],0)).normalized();sign=t[3]*(-1 if math.prod(scale)<0 else 1);gloss.inputs['Tangent'].default_value=tw
 for i in range(3):tangent_node.inputs[i].default_value=tw[i]
 gloss.inputs['Rotation'].default_value=theta*sign/(2*math.pi)
 for dist in ['GGX','MULTI_GGX']:
  gloss.distribution=dist
  for furnace in ([False,True] if name=='nonuniform' else [False]):
   emitter.hide_render=furnace;bg.inputs['Strength'].default_value=1 if furnace else 0
   label=f'{name}-{dist}-'+('furnace' if furnace else 'rect');folder=root/label;folder.mkdir(exist_ok=True)
   params={'case':name,'tangent_authored':t,'scale':scale,'rotation_Cell':theta,'tangent_world':list(tw),'rotation_Cycles_turns':gloss.inputs['Rotation'].default_value,'anisotropy_runtime':gloss.inputs['Anisotropy'].default_value,'roughness_runtime':gloss.inputs['Roughness'].default_value,'distribution':dist,'furnace':furnace}
   (folder/'parameters.json').write_text(json.dumps(params,indent=2)+'\n');bpy.ops.wm.save_as_mainfile(filepath=str(folder/'reference.blend'))
   for seed in [11,37,101]:
    c.seed=seed;s.render.filepath=str(folder/f'seed{seed}.exr');bpy.ops.render.render(write_still=True)
    im=bpy.data.images.load(s.render.filepath,check_existing=False);colorspace=im.colorspace_settings.name;px=list(im.pixels[:]);bpy.data.images.remove(im);raw=struct.pack('<'+'f'*len(px),*px);(folder/f'seed{seed}.f32le').write_bytes(raw)
    means=[sum(px[k::4])/(len(px)/4)for k in range(3)];assert all(math.isfinite(v)and v>=0 for v in px);meta['outputs'].append(dict(params,seed=seed,mean_rgb=means,loaded_colorspace=colorspace,path=s.render.filepath,sha256=hashlib.sha256(raw).hexdigest()))
meta['completed_utc']=datetime.datetime.now(datetime.timezone.utc).isoformat();(root/'completed.json').write_text(json.dumps(meta,indent=2)+'\n')
