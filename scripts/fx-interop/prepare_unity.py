#!/usr/bin/env python3
"""Creates only a new temporary Unity project; never touches a user project."""
import json
import shutil
import sys
from pathlib import Path

root = Path(sys.argv[1] if len(sys.argv) > 1 else "/private/tmp/cell-fx-interop/unity").resolve()
project = root / "project"
if project.exists():
    raise SystemExit("refusing to overwrite existing Unity project")
(project / "Assets/Editor").mkdir(parents=True)
(project / "Packages").mkdir()
(project / "ProjectSettings").mkdir()
source = Path(__file__).resolve().parent
shutil.copyfile(source / "UnitySample.cs", project / "Assets/Editor/CellFxInteropSample.cs")
shutil.copyfile(source / "UnitySmoke.shader", project / "Assets/CellFxInteropSmoke.shader")
(project / "ProjectSettings/ProjectVersion.txt").write_text("m_EditorVersion: 6000.5.10f1\n")
(project / "Packages/manifest.json").write_text(json.dumps({"dependencies": {
    "com.unity.modules.particlesystem": "1.0.0",
    "com.unity.modules.imageconversion": "1.0.0"
}}, indent=2) + "\n")
print(project)
