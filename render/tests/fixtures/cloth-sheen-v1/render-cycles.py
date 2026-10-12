"""Controlled Cycles reference for pathtrace_sheen_jobs, no denoising/display gate.
Run only in an approved CPU/GPU queue:
  blender --background --python render-cycles.py -- /Volumes/App/codex/.../cycles01
The destination must not exist. Raw .rgba32f and EXR are linear radiance.
"""
import hashlib
import json
import math
from pathlib import Path
import sys

import bpy
import numpy as np
from mathutils import Vector

out = Path(sys.argv[sys.argv.index("--") + 1]).resolve()
assert out.is_relative_to(Path("/Volumes/App/codex"))
out.mkdir(parents=False, exist_ok=False)
bpy.ops.wm.read_factory_settings(use_empty=True)
scene = bpy.context.scene
scene.render.engine = "CYCLES"
scene.cycles.device = "CPU"
scene.cycles.samples = 512
scene.cycles.use_denoising = False
scene.cycles.use_adaptive_sampling = False
scene.cycles.seed = 721
scene.cycles.max_bounces = 2
scene.cycles.diffuse_bounces = 2
scene.cycles.glossy_bounces = 2
scene.render.resolution_x = scene.render.resolution_y = 32
scene.render.resolution_percentage = 100
scene.render.film_transparent = False
scene.render.image_settings.file_format = "OPEN_EXR"
scene.render.image_settings.color_mode = "RGBA"
scene.render.image_settings.color_depth = "32"
scene.view_settings.view_transform = "Standard"
scene.view_settings.exposure = 0
scene.view_settings.gamma = 1
world = bpy.data.worlds.new("white-environment")
world.use_nodes = True
world.node_tree.nodes["Background"].inputs["Color"].default_value = (1, 1, 1, 1)
world.node_tree.nodes["Background"].inputs["Strength"].default_value = 1
scene.world = world
mesh = bpy.data.meshes.new("plane")
mesh.from_pydata([(-10,-10,0),(10,-10,0),(10,10,0),(-10,10,0)], [], [(0,1,2),(0,2,3)])
mesh.update()
obj = bpy.data.objects.new("cloth", mesh)
scene.collection.objects.link(obj)
mat = bpy.data.materials.new("microfiber")
mat.use_nodes = True
obj.data.materials.append(mat)
bsdf = mat.node_tree.nodes.get("Principled BSDF")
bsdf.inputs["Metallic"].default_value = 0
bsdf.inputs["Roughness"].default_value = 0.5
bsdf.inputs["IOR"].default_value = 1
bsdf.inputs["Specular IOR Level"].default_value = 0
bsdf.inputs["Coat Weight"].default_value = 0
bsdf.inputs["Transmission Weight"].default_value = 0
bsdf.inputs["Subsurface Weight"].default_value = 0
bsdf.inputs["Sheen Weight"].default_value = 1
if "Diffuse Roughness" in bsdf.inputs:
    bsdf.inputs["Diffuse Roughness"].default_value = 0
camera_data = bpy.data.cameras.new("orthographic")
camera_data.type = "ORTHO"
camera_data.ortho_scale = 0.25
camera_data.clip_start = 0.01
camera_data.clip_end = 100
camera = bpy.data.objects.new("camera", camera_data)
scene.collection.objects.link(camera)
scene.camera = camera
cases = [(0.25,1,0,[1,1,1]),(0.5,0.5,0,[0.2,0.4,0.8]),(1,0.2,0,[1,1,1]),
         (0.25,0.2,1,[1,1,1]),(0.5,0.5,0.7,[0.2,0.4,0.8]),(1,1,1,[1,1,1])]
manifest = {"blender_version":bpy.app.version_string,
            "blender_binary_sha256":hashlib.sha256(Path(bpy.app.binary_path).read_bytes()).hexdigest(),
            "source_sha256":hashlib.sha256(Path(__file__).read_bytes()).hexdigest(),
            "width":32,"height":32,"spp":512,"denoising":False,"linear":True,
            "seed":721,"max_bounces":2,"diffuse_bounces":2,"glossy_bounces":2,
            "cpu_threads":scene.render.threads,"cases":[]}
for i, (rough, mu, base, tint) in enumerate(cases):
    bsdf.inputs["Base Color"].default_value = (base,base,base,1)
    bsdf.inputs["Sheen Roughness"].default_value = rough
    bsdf.inputs["Sheen Tint"].default_value = (*tint,1)
    camera.location = (3*math.sqrt(1-mu*mu),0,3*mu)
    camera.rotation_euler = (-Vector(camera.location)).to_track_quat("-Z","Y").to_euler()
    scene.render.filepath = str(out / f"case{i}.exr")
    bpy.ops.render.render(write_still=True)
    image = bpy.data.images.load(scene.render.filepath, check_existing=False)
    rgba = np.array(image.pixels[:],dtype="<f4").reshape((32,32,4))
    assert np.isfinite(rgba).all() and (rgba >= 0).all()
    rgba.tofile(out / f"case{i}.rgba32f")
    manifest["cases"].append({"index":i,"roughness":rough,"mu":mu,"base":base,"tint":tint,
                              "mean":rgba[:,:,:3].mean(axis=(0,1),dtype=np.float64).tolist(),
                              "raw_sha256":hashlib.sha256(rgba.tobytes()).hexdigest(),
                              "exr_sha256":hashlib.sha256(Path(scene.render.filepath).read_bytes()).hexdigest(),
                              "camera_position":list(camera.location),
                              "node_inputs":{socket.name: list(socket.default_value) if hasattr(socket.default_value,"__len__") else socket.default_value
                                             for socket in bsdf.inputs if hasattr(socket,"default_value")}})
    bpy.data.images.remove(image)
(out / "manifest.json").write_text(json.dumps(manifest,indent=2)+"\n")
