#!/usr/bin/env python3
"""Create a temporary project with installed plugins, without touching user projects."""
import json
import sys
from pathlib import Path

output = Path(sys.argv[1] if len(sys.argv) > 1 else "/private/tmp/cell-fx-interop/unreal").resolve()
root = output / "project"
if root.exists():
    raise SystemExit("refusing to overwrite existing Unreal project")
(root / "Config").mkdir(parents=True)
(root / "Content").mkdir()
(root / "CellFxInterop.uproject").write_text(json.dumps({
    "FileVersion": 3, "EngineAssociation": "5.8", "Category": "Cell acceptance",
    "Description": "Disposable interop fixture; does not reference a user project.",
    "Plugins": [{"Name": name, "Enabled": True} for name in
                ["PythonScriptPlugin", "EditorScriptingUtilities", "Niagara"]]
}, indent=2) + "\n")
(root / "Config/DefaultEngine.ini").write_text("""[/Script/Engine.RendererSettings]
r.RayTracing=False
r.DynamicGlobalIlluminationMethod=0
r.ReflectionMethod=0
r.Shadow.Virtual.Enable=0
r.Nanite.ProjectEnabled=False
r.DefaultFeature.AutoExposure=False
r.AllowStaticLighting=False
[/Script/Engine.Engine]
bUseFixedFrameRate=True
FixedFrameRate=60.0
""")
print(root / "CellFxInterop.uproject")
