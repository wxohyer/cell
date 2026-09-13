"""Run with Blender --background --factory-startup --python ... -- OUTPUT."""
import json
import math
import sys
from pathlib import Path

import bpy
from mathutils import Vector

output = Path(sys.argv[sys.argv.index("--") + 1]).resolve()
frames = output / "frames"
frames.mkdir(parents=True, exist_ok=True)
if any(frames.iterdir()):
    raise RuntimeError("frame directory must be empty; preserve earlier evidence")
bpy.ops.object.select_all(action="SELECT")
bpy.ops.object.delete(use_global=False)
scene = bpy.context.scene
scene.render.engine = "CYCLES"
scene.cycles.device = "CPU"
scene.cycles.samples = 64
scene.cycles.use_denoising = False
scene.render.threads_mode = "FIXED"
scene.render.threads = 4
scene.render.resolution_x = scene.render.resolution_y = 124
scene.render.resolution_percentage = 100
scene.render.film_transparent = True
scene.render.image_settings.file_format = "PNG"
scene.render.image_settings.color_mode = "RGBA"
scene.render.image_settings.color_depth = "8"
scene.view_settings.view_transform = "Standard"
scene.view_settings.look = "None"
scene.view_settings.exposure = 0
scene.view_settings.gamma = 1
scene.world.use_nodes = True
scene.world.node_tree.nodes["Background"].inputs["Color"].default_value = (0.7, 0.78, 1, 1)
scene.world.node_tree.nodes["Background"].inputs["Strength"].default_value = 0.65
bpy.ops.object.camera_add(location=(0, -5, 1.5))
camera = bpy.context.object
camera.rotation_euler = (Vector((0, 0, 1.4)) - camera.location).to_track_quat("-Z", "Y").to_euler()
camera.data.type = "ORTHO"
camera.data.ortho_scale = 3.3
scene.camera = camera
material = bpy.data.materials.new("Blender smoke volume")
material.use_nodes = True
nodes = material.node_tree.nodes
nodes.clear()
volume = nodes.new("ShaderNodeVolumePrincipled")
volume.inputs["Density"].default_value = 1.5
volume.inputs["Color"].default_value = (0.48, 0.52, 0.58, 1)
volume.inputs["Emission Color"].default_value = (0.15, 0.18, 0.23, 1)
volume.inputs["Emission Strength"].default_value = 0.12
out = nodes.new("ShaderNodeOutputMaterial")
material.node_tree.links.new(volume.outputs["Volume"], out.inputs["Volume"])
puffs = []
for i in range(7):
    bpy.ops.mesh.primitive_uv_sphere_add(segments=16, ring_count=8)
    obj = bpy.context.object
    obj.name = f"Smoke volume {i}"
    obj.data.materials.append(material)
    puffs.append(obj)
for i in range(16):
    t = i / 16
    for j, obj in enumerate(puffs):
        age = (j / 7 + t * .5) % 1
        obj.location = (.24 * math.sin(age * 7 + j * .8), .14 * math.cos(j * 2), .35 + age * 2)
        radius = .22 + age * .32
        obj.scale = (radius, radius * .8, radius * 1.12)
    scene.render.filepath = str(frames / f"frame_{i:03d}.png")
    bpy.ops.render.render(write_still=True)
    print(f"CELL_FX_FRAME {i + 1}/16", flush=True)
bpy.ops.wm.save_as_mainfile(filepath=str(output / "smoke.blend"))
(output / "provenance.json").write_text(json.dumps({
    "source_tool": "Blender", "source_version": bpy.app.version_string,
    "source_engine": "Cycles CPU, 64 samples", "sample": "animated smoke volume meshes",
    "source_project": str(output / "smoke.blend"), "baked": True,
    "bake_view": "fixed orthographic camera; volume lighting is baked",
    "license_note": "Procedural acceptance fixture authored for Cell; no external content."
}, indent=2) + "\n")
