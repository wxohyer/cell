"""Run with Blender --background --python ... -- OUTPUT_DIR.

Matches Cell's explicit coefficients, analytic cube, index-one boundary,
unit-radiance environment, orthographic camera, and linear pixel output.
The compound volume model is used deliberately: Principled SSS remaps albedo
and radius. This reference is a physical coefficient match, not a UI match.
"""
import bpy, json, math, struct, sys
from pathlib import Path
out=Path(sys.argv[sys.argv.index('--')+1]);assert str(out).startswith('/Volumes/App/codex/');out.mkdir(parents=True,exist_ok=False)
bpy.ops.object.select_all(action='SELECT');bpy.ops.object.delete(use_global=False)
scene=bpy.context.scene;scene.render.engine='CYCLES';scene.cycles.device='CPU';scene.cycles.samples=4096
scene.cycles.use_denoising=False;scene.cycles.use_adaptive_sampling=False;scene.cycles.max_bounces=32
scene.cycles.diffuse_bounces=32;scene.cycles.glossy_bounces=32;scene.cycles.transmission_bounces=32;scene.cycles.volume_bounces=32;scene.cycles.transparent_max_bounces=32
scene.render.resolution_x=16;scene.render.resolution_y=16;scene.render.resolution_percentage=100
scene.render.threads_mode='FIXED';scene.render.threads=2
scene.render.film_transparent=False;scene.view_settings.view_transform='Raw';scene.view_settings.exposure=0;scene.view_settings.gamma=1
world=bpy.data.worlds.new('unit radiance');world.use_nodes=True;world.node_tree.nodes['Background'].inputs['Color'].default_value=(1,1,1,1);world.node_tree.nodes['Background'].inputs['Strength'].default_value=1;scene.world=world
bpy.ops.mesh.primitive_cube_add(size=2);cube=bpy.context.object
bpy.ops.object.camera_add(location=(0,0,4));camera=bpy.context.object;camera.data.type='ORTHO';camera.data.ortho_scale=.25;camera.data.clip_start=.01;scene.camera=camera
material=bpy.data.materials.new('matched homogeneous random walk');material.use_nodes=True;cube.data.materials.append(material)
nodes=material.node_tree.nodes;nodes.clear();links=material.node_tree.links
output=nodes.new('ShaderNodeOutputMaterial');glass=nodes.new('ShaderNodeBsdfGlass');glass.inputs['Color'].default_value=(1,1,1,1);glass.inputs['Roughness'].default_value=0;glass.inputs['IOR'].default_value=1;diffuse=nodes.new('ShaderNodeBsdfDiffuse');diffuse.inputs['Roughness'].default_value=0;mix=nodes.new('ShaderNodeMixShader');links.new(diffuse.outputs[0],mix.inputs[1]);links.new(glass.outputs[0],mix.inputs[2]);links.new(mix.outputs[0],output.inputs['Surface'])
scatter=nodes.new('ShaderNodeVolumeScatter');absorption=nodes.new('ShaderNodeVolumeAbsorption');add=nodes.new('ShaderNodeAddShader');links.new(scatter.outputs[0],add.inputs[0]);links.new(absorption.outputs[0],add.inputs[1]);links.new(add.outputs[0],output.inputs['Volume'])
report=dict(build_hash=bpy.app.build_hash.decode(),build_date=bpy.app.build_date.decode(),node_distributions={'glass':glass.distribution,'volume_scatter_phase':getattr(scatter,'phase',None)},threads=2,model='homogeneous HG Volume Scatter plus Volume Absorption with IOR=1 Glass boundary; not Principled SSS',mapping={'surface':'Glass BSDF white, roughness 0, IOR 1; Diffuse BSDF only for ordinary closure', 'sigma_t':'1 / radius in world units', 'sigma_s':'albedo * sigma_t', 'sigma_a':'(1-albedo) * sigma_t', 'volume_scatter':'density=max(sigma_t); color=sigma_s / density; anisotropy=g', 'volume_absorption':'density=max(sigma_t); color=1 - sigma_a / density', 'mixed':'separate complete scatter and ordinary closure renders, linear RGB convex mixture at weight0.5'},blender=bpy.app.version_string,engine='CYCLES CPU',samples=scene.cycles.samples,denoise=False,max_bounces=32,volume_bounces=32,exposure=0,view_transform='Raw',camera={'ortho_scale':.25,'position':[0,0,4]},geometry={'cube_side':2},cases={})
# Each physical walk uses its dielectric boundary at every exit. Mixing a
# surface closure here would draw the weight again on exit, which is a different
# transport model. The complete-closure mixture is composed in linear radiance.
captured={}
for name,albedo,radius,g,weight in [('white',[1]*3,[1]*3,0,1),('absorb',[0]*3,[1,2,4],0,1),('scatter',[.9,.7,.4],[1]*3,0,1),('forward',[.9,.7,.4],[1]*3,.7,1),('backward',[.9,.7,.4],[1]*3,-.7,1),('ordinary',[.9,.7,.4],[1]*3,0,0)]:
    diffuse.inputs['Color'].default_value=(*albedo,1);mix.inputs[0].default_value=weight
    sigma=[1/r for r in radius];density=max(sigma)
    scatter.inputs['Color'].default_value=(*[a*s/density for a,s in zip(albedo,sigma)],1);scatter.inputs['Density'].default_value=density;scatter.inputs['Anisotropy'].default_value=g
    absorption.inputs['Color'].default_value=(*[1-(1-a)*s/density for a,s in zip(albedo,sigma)],1);absorption.inputs['Density'].default_value=density
    scene.render.image_settings.file_format='OPEN_EXR';scene.render.image_settings.color_depth='32';scene.render.filepath=str(out/(name+'.exr'))
    bpy.ops.render.render(write_still=True)
    rendered=bpy.data.images.load(str(out/(name+'.exr')),check_existing=False)
    pixels=list(rendered.pixels[:]);assert len(pixels)==16*16*4 and all(math.isfinite(v) for v in pixels)
    bpy.data.images.remove(rendered)
    captured[name]=pixels
    (out/(name+'.rgba32le')).write_bytes(struct.pack('<%df'%len(pixels),*pixels))
    means=[sum(pixels[c::4])/(16*16) for c in range(3)];report['cases'][name]=dict(mean=means,albedo=albedo,radius=radius,anisotropy=g,weight=weight,sigma_t=sigma)
mixed=[.5*(a+b) for a,b in zip(captured['scatter'],captured['ordinary'])]
(out/'mixed.rgba32le').write_bytes(struct.pack('<%df'%len(mixed),*mixed))
report['cases']['mixed']=dict(mean=[sum(mixed[c::4])/(16*16) for c in range(3)],albedo=[.9,.7,.4],radius=[1,1,1],anisotropy=0,weight=.5,sigma_t=[1,1,1],method='linear radiance convex mixture of complete scatter and ordinary closure renders; no repeated boundary selection')
(out/'reference.json').write_text(json.dumps(report,indent=2)+'\n')
print(json.dumps(report,indent=2))
