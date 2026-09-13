"""Run inside the installed UE Python commandlet. Reports actual exposed capabilities."""
import json
import os
from pathlib import Path

import unreal

root = Path(os.environ.get("CELL_FX_OUTPUT", "/private/tmp/cell-fx-interop/unreal")).resolve()
result = {
    "source_tool": "Unreal Engine", "source_version": unreal.SystemLibrary.get_engine_version(),
    "status": "capability_probe_only", "rendered": False,
    "baker_classes": [name for name in dir(unreal) if "Niagara" in name and "Baker" in name],
}
for name in result["baker_classes"] + ["NiagaraSystem", "NiagaraComponent", "RenderingLibrary"]:
    cls = getattr(unreal, name)
    result[name] = [member for member in dir(cls) if any(part in member.lower() for part in
                    ["bake", "render_target", "simulat", "advance", "capture", "age", "seek"])]
samples = {}
for name in ["RadialBurst", "SimpleExplosion", "FountainLightweight"]:
    path = f"/Niagara/DefaultAssets/Templates/Systems/{name}.{name}"
    asset = unreal.load_asset(path)
    samples[path] = str(asset.get_class().get_name()) if asset else None
result["installed_official_samples"] = samples
(root / "capabilities.json").write_text(json.dumps(result, indent=2) + "\n")
print("CELL_FX_UE_PROBE " + json.dumps(result))
