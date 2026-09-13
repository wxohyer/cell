"""UE-native Niagara + SceneCapture fallback when Baker has no Python texture API."""
import json
import os
import sys
import traceback
from pathlib import Path

import unreal

sys.path.insert(0, str(Path(__file__).resolve().parent))
from pack_atlas import write_png

root = Path(os.environ.get("CELL_FX_OUTPUT", "/private/tmp/cell-fx-interop/unreal")).resolve()
frames = root / "frames"
frames.mkdir(exist_ok=True)
try:
    if any(frames.iterdir()):
        raise RuntimeError("frame directory must be empty; retain earlier attempt")
    world = unreal.EditorLoadingAndSavingUtils.new_blank_map(False)
    if world is None:
        raise RuntimeError("no commandlet editor world for SceneCapture")
    actors = unreal.get_editor_subsystem(unreal.EditorActorSubsystem)
    effect = actors.spawn_actor_from_class(unreal.NiagaraActor, unreal.Vector(0, 0, 0))
    component = effect.get_component_by_class(unreal.NiagaraComponent)
    source_asset = "/Niagara/DefaultAssets/Templates/Systems/RadialBurst.RadialBurst"
    system = unreal.load_asset(source_asset)
    if system is None:
        raise RuntimeError("installed Niagara template missing")
    component.set_force_solo(True)
    component.set_asset(system)
    component.set_rendering_enabled(True)
    capture_actor = actors.spawn_actor_from_class(unreal.SceneCapture2D, unreal.Vector(-400, 0, 0), unreal.Rotator(0, 0, 0))
    capture = capture_actor.get_component_by_class(unreal.SceneCaptureComponent2D)
    capture.set_editor_property("projection_type", unreal.CameraProjectionMode.ORTHOGRAPHIC)
    capture.set_editor_property("ortho_width", 500.0)
    capture.set_editor_property("capture_every_frame", False)
    capture.set_editor_property("capture_on_movement", False)
    capture.set_editor_property("capture_source", unreal.SceneCaptureSource.SCS_SCENE_COLOR_HDR)
    target = unreal.RenderingLibrary.create_render_target2d(
        world, 124, 124, unreal.TextureRenderTargetFormat.RTF_RGBA16F, unreal.LinearColor(0, 0, 0, 1), False, False)
    capture.set_editor_property("texture_target", target)
    def encode_srgb(v):
        v = max(0.0, min(1.0, float(v)))
        return round(255 * (12.92 * v if v <= .0031308 else 1.055 * v ** (1 / 2.4) - .055))
    for i in range(16):
        component.activate(True)
        component.advance_simulation(4 + i * 4, 1 / 64)
        capture.capture_scene()
        pixels = unreal.RenderingLibrary.read_render_target_raw(world, target, False)
        if len(pixels) != 124 * 124:
            raise RuntimeError(f"unexpected UE readback length: {len(pixels)}")
        diagnostic = {"frame": i, "component_active": component.is_active(),
                      "rgba_min": [min(getattr(p, c) for p in pixels) for c in "rgba"],
                      "rgba_max": [max(getattr(p, c) for p in pixels) for c in "rgba"]}
        (root / f"readback-{i:03d}.json").write_text(json.dumps(diagnostic, indent=2) + "\n")
        rows = []
        for y in range(124):
            row = bytearray()
            for x in range(124):
                p = pixels[y * 124 + x]
                # SCS_SCENE_COLOR_HDR stores inverse opacity in A and premultiplied linear RGB.
                a = max(0.0, min(1.0, 1 - p.a))
                row.extend([encode_srgb(p.r / a), encode_srgb(p.g / a), encode_srgb(p.b / a), round(a * 255)]
                           if a > 1e-6 else [0, 0, 0, 0])
            rows.append(row)
        if not any(row[x] for row in rows for x in range(3, len(row), 4)):
            raise RuntimeError(f"Niagara SceneCapture frame {i} has zero visible alpha; rendering not verified")
        write_png(frames / f"frame_{i:03d}.png", 124, 124, rows)
        print(f"CELL_FX_FRAME {i + 1}/16")
    (root / "provenance.json").write_text(json.dumps({
        "source_tool": "Unreal Engine", "source_version": unreal.SystemLibrary.get_engine_version(),
        "source_engine": "Niagara + native SceneCapture2D HDR readback", "sample": source_asset,
        "source_project": str(root / "project/CellFxInterop.uproject"), "baked": True,
        "bake_view": "fixed orthographic camera; template simulation baked",
        "license_note": "Rendered from installed Epic Niagara engine template; subject to source engine content license.",
        "baker_status": "Texture Baker entry is private C++, not Python exposed; native SceneCapture fallback used."
    }, indent=2) + "\n")
except Exception:
    (root / "render-failure.txt").write_text(traceback.format_exc())
    raise
