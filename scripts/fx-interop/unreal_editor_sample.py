"""Capture Niagara across real Editor frames; no busy wait and no user-window input."""
import json
import hashlib
import math
import os
import sys
import struct
import time
import traceback
from pathlib import Path

import unreal

sys.path.insert(0, str(Path(__file__).resolve().parent))
from pack_atlas import write_png

ROOT = Path(os.environ.get("CELL_FX_OUTPUT", "/private/tmp/cell-fx-interop/unreal")).resolve()
FRAMES = ROOT / "frames"
SOURCE = "/Niagara/DefaultAssets/Templates/Systems/RadialBurst.RadialBurst"
STATE = {"phase": "initialize", "ticks": 0, "frame": 0, "started": time.monotonic(), "raw_frames": []}
HANDLE = None
unreal.EditorPythonScripting.set_keep_python_script_alive(True)


def finish(error=None):
    global HANDLE
    if error:
        (ROOT / "editor-failure.txt").write_text(error)
        unreal.log_error("CELL_FX_EDITOR_FAILED " + error)
    else:
        # This installed template is additive: inverse-opacity is 1 even where
        # radiance is nonzero. Encode its real rendered radiance as straight RGB
        # plus an intensity weight, and carry the scale for Cell's additive mode.
        if not all(abs(p[3] - 1) < 1e-5 for frame in STATE["raw_frames"] for p in frame):
            raise RuntimeError("template alpha semantics changed; review capture normalization")
        peak = max(max(p[:3]) for frame in STATE["raw_frames"] for p in frame)
        gain = 2 ** math.ceil(math.log2(max(1.0, peak)))
        if gain > 16:
            raise RuntimeError("radiance requires intensity beyond Cell v1 budget")
        raw_directory = ROOT / "raw-frames"
        raw_directory.mkdir(exist_ok=True)
        raw_evidence = []
        for i, frame in enumerate(STATE["raw_frames"]):
            raw_path = raw_directory / f"frame_{i:03d}.rgba32f"
            raw_bytes = b"".join(struct.pack("<4f", *p) for p in frame)
            raw_path.write_bytes(raw_bytes)
            raw_evidence.append({"file": str(raw_path), "sha256": hashlib.sha256(raw_bytes).hexdigest(),
                                 "width": 124, "height": 124, "format": "rgba32f_le",
                                 "alpha_semantics": "inverse_opacity"})
            rows = []
            for y in range(124):
                row = bytearray()
                for x in range(124):
                    p = frame[y * 124 + x]
                    maximum = max(p[:3])
                    a = max(0.0, min(1.0, maximum / gain))
                    row.extend([srgb(p[0] / maximum), srgb(p[1] / maximum), srgb(p[2] / maximum), round(a * 255)]
                               if maximum > 1e-7 else [0, 0, 0, 0])
                rows.append(row)
            write_png(FRAMES / f"frame_{i:03d}.png", 124, 124, rows)
        (ROOT / "provenance.json").write_text(json.dumps({
            "source_tool": "Unreal Engine", "source_version": unreal.SystemLibrary.get_engine_version(),
            "source_engine": "Niagara + SceneCapture2D in normal Editor Slate frame loop",
            "sample": SOURCE, "source_project": str(ROOT / "project/CellFxInterop.uproject"),
            "baked": True, "bake_view": "fixed orthographic camera; original Niagara simulation baked",
            "license_note": "Rendered from installed Epic Niagara template; source engine content license applies.",
            "baker_status": "Baker texture execute API not Python exposed; normal Editor SceneCapture fallback.",
            "capture_start_seconds": .25, "simulation_step_seconds": 1 / 64,
            "capture_fps": 32,
            "alpha_source": "derived_from_additive_radiance",
            "alpha_semantics": "additive_intensity_weight_not_physical_opacity",
            "recommended_blend": "additive", "recommended_intensity": gain,
            "radiance_peak": peak,
            "raw_frames": raw_evidence,
            "normalization": "A=max(linear RGB)/gain; straight RGB=linear RGB/max(RGB); encode sRGB. Cell additive intensity=gain restores radiance up to RGBA8 quantization.",
        }, indent=2) + "\n")
        unreal.log("CELL_FX_EDITOR_DONE")
    if HANDLE is not None:
        unreal.unregister_slate_post_tick_callback(HANDLE)
        HANDLE = None
    if unreal.get_editor_subsystem(unreal.LevelEditorSubsystem).is_in_play_in_editor():
        unreal.get_editor_subsystem(unreal.LevelEditorSubsystem).editor_request_end_play()
    unreal.EditorPythonScripting.set_keep_python_script_alive(False)


def srgb(v):
    v = max(0.0, min(1.0, float(v)))
    return round(255 * (12.92 * v if v <= .0031308 else 1.055 * v ** (1 / 2.4) - .055))


def tick(delta):
    try:
        STATE["ticks"] += 1
        if time.monotonic() - STATE["started"] > 240:
            raise RuntimeError("normal Editor capture exceeded 240s; phase=" + STATE["phase"])
        if STATE["phase"] == "initialize":
            FRAMES.mkdir(exist_ok=True)
            if any(FRAMES.iterdir()):
                raise RuntimeError("frame directory must be empty; preserve previous capture")
            world = unreal.EditorLoadingAndSavingUtils.new_blank_map(False)
            actors = unreal.get_editor_subsystem(unreal.EditorActorSubsystem)
            effect = actors.spawn_actor_from_class(unreal.NiagaraActor, unreal.Vector(0, 0, 0))
            component = effect.get_component_by_class(unreal.NiagaraComponent)
            component.set_force_solo(True)
            component.set_editor_property("wait_for_compilation_on_activate", False)
            component.set_asset(unreal.load_asset(SOURCE))
            component.set_rendering_enabled(True)
            component.init_for_performance_baseline()
            component.set_age_update_mode(unreal.NiagaraAgeUpdateMode.DESIRED_AGE)
            component.set_seek_delta(1 / 64)
            component.set_can_render_while_seeking(True)
            camera = actors.spawn_actor_from_class(unreal.SceneCapture2D, unreal.Vector(-400, 0, 0), unreal.Rotator(0, 0, 0))
            capture = camera.get_component_by_class(unreal.SceneCaptureComponent2D)
            capture.set_editor_property("projection_type", unreal.CameraProjectionMode.ORTHOGRAPHIC)
            capture.set_editor_property("ortho_width", 500.0)
            capture.set_editor_property("capture_every_frame", False)
            capture.set_editor_property("capture_on_movement", False)
            capture.set_editor_property("capture_source", unreal.SceneCaptureSource.SCS_SCENE_COLOR_HDR)
            target = unreal.RenderingLibrary.create_render_target2d(
                world, 124, 124, unreal.TextureRenderTargetFormat.RTF_RGBA16F, unreal.LinearColor(0, 0, 0, 1), False, False)
            capture.set_editor_property("texture_target", target)
            STATE.update(world=world, effect=effect, component=component, camera=camera,
                         capture=capture, target=target, phase="wait_pie", next_tick=STATE["ticks"] + 20)
            level_editor = unreal.get_editor_subsystem(unreal.LevelEditorSubsystem)
            level_editor.editor_set_viewport_realtime(True)
            level_editor.editor_play_simulate()
            unreal.log("CELL_FX_EDITOR_WAITING_FOR_SIMULATE_WORLD")
            return
        if STATE["ticks"] < STATE["next_tick"]:
            return
        if STATE["phase"] == "wait_pie":
            worlds = unreal.EditorLevelLibrary.get_pie_worlds(False)
            if not worlds:
                STATE["next_tick"] = STATE["ticks"] + 10
                return
            world = worlds[0]
            effect = unreal.GameplayStatics.get_all_actors_of_class(world, unreal.NiagaraActor)[0]
            camera = unreal.GameplayStatics.get_all_actors_of_class(world, unreal.SceneCapture2D)[0]
            component = effect.get_component_by_class(unreal.NiagaraComponent)
            capture = camera.get_component_by_class(unreal.SceneCaptureComponent2D)
            # AgeUpdateMode/DesiredAge/SeekDelta are not UPROPERTY fields, so PIE
            # duplication resets them. Configure the actual game-world instance.
            component.set_force_solo(True)
            component.init_for_performance_baseline()
            component.set_age_update_mode(unreal.NiagaraAgeUpdateMode.DESIRED_AGE)
            component.set_seek_delta(1 / 64)
            component.set_can_render_while_seeking(True)
            component.set_desired_age(0)
            target = unreal.RenderingLibrary.create_render_target2d(
                world, 124, 124, unreal.TextureRenderTargetFormat.RTF_RGBA16F, unreal.LinearColor(0, 0, 0, 1), False, False)
            capture.set_editor_property("texture_target", target)
            STATE.update(world=world, effect=effect, component=component, camera=camera,
                         capture=capture, target=target, phase="activate", next_tick=STATE["ticks"] + 20)
            unreal.log("CELL_FX_EDITOR_SIMULATE_WORLD_READY")
            return
        component = STATE["component"]
        if STATE["phase"] == "activate":
            component.activate(True)
            if not component.is_active():
                STATE["next_tick"] = STATE["ticks"] + 10
                if STATE["ticks"] % 100 == 0:
                    unreal.log("CELL_FX_EDITOR_ACTIVATION_PENDING")
                return
            STATE.update(phase="simulate", next_tick=STATE["ticks"] + 2)
            unreal.log("CELL_FX_EDITOR_ACTIVE")
            return
        if STATE["phase"] == "simulate":
            component.set_desired_age(.25 + STATE["frame"] / 32)
            STATE.update(phase="capture", next_tick=STATE["ticks"] + (20 if STATE["frame"] == 0 else 4))
            return
        if STATE["phase"] == "capture":
            STATE["capture"].capture_scene()
            pixels = unreal.RenderingLibrary.read_render_target_raw(STATE["world"], STATE["target"], False)
            diagnostic = {"frame": STATE["frame"], "component_active": component.is_active(),
                          "desired_age": component.get_desired_age(),
                          "age_update_mode": str(component.get_age_update_mode()),
                          "actor_position": str(STATE["effect"].get_actor_location()),
                          "camera_position": str(STATE["camera"].get_actor_location()),
                          "camera_rotation": str(STATE["camera"].get_actor_rotation()),
                          "rgba_min": [min(getattr(p, c) for p in pixels) for c in "rgba"],
                          "rgba_max": [max(getattr(p, c) for p in pixels) for c in "rgba"]}
            (ROOT / f"editor-readback-{STATE['frame']:03d}.json").write_text(json.dumps(diagnostic, indent=2) + "\n")
            if len(pixels) != 124 * 124:
                raise RuntimeError("unexpected readback length")
            raw = [(float(p.r), float(p.g), float(p.b), float(p.a)) for p in pixels]
            if not any(max(p[:3]) > 1e-5 for p in raw):
                raise RuntimeError("normal Editor active Niagara capture has zero rendered radiance")
            STATE["raw_frames"].append(raw)
            unreal.log(f"CELL_FX_EDITOR_FRAME {STATE['frame'] + 1}/16")
            STATE["frame"] += 1
            if STATE["frame"] == 16:
                finish()
            else:
                STATE.update(phase="simulate", next_tick=STATE["ticks"] + 2)
    except Exception:
        finish(traceback.format_exc())


HANDLE = unreal.register_slate_post_tick_callback(tick)
unreal.log("CELL_FX_EDITOR_CALLBACK_REGISTERED")
