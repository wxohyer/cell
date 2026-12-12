"""Build two independent Core Wasm modules and verify the sealed API projections."""
import json
import os
from pathlib import Path
import subprocess
import sys

here = Path(__file__).resolve().parent
root = here.parents[2]
out = Path(sys.argv[1]).resolve()
out.mkdir(exist_ok=True, parents=True)


def run(*args, **kwargs):
    return subprocess.check_output(args, cwd=root, text=True, **kwargs)


def build(*args):
    events = run("cargo", "build", "--locked", "--offline", "--message-format=json", *args)
    binaries = {}
    for line in events.splitlines():
        event = json.loads(line)
        if event["reason"] == "compiler-artifact":
            for path in event["filenames"]:
                if path.endswith(".rlib") or path == event["executable"]:
                    binaries[event["target"]["name"]] = Path(path)
    return binaries


sdk = "cell_blueprint_function"
target = "wasm32-unknown-unknown"
native = build("-p", "cell_blueprint_function_wasm", "--bin", "cell-function-pack")
wasm = build("-p", sdk, "--lib", "--target", target)
rust = ["rustc", "--edition", "2024", here / "engine.rs"]
run(*rust, "-L", f"dependency={native[sdk].parent}", "--extern", f"{sdk}={native[sdk]}",
    "--extern", f"serde_json={native['serde_json']}", "-o", out / "describe")
api = out / "rust.api.json"
api.write_text(run(out / "describe"))
assert json.loads(api.read_text()) == json.loads((here / "engine.api.json").read_text())
run(*rust, "-L", f"dependency={native[sdk].parent}", "-L", f"dependency={wasm[sdk].parent / 'deps'}", "--extern", f"{sdk}={wasm[sdk]}",
    "--crate-type", "cdylib", "--target", target, "-C", "opt-level=s",
    "-C", "link-arg=--max-memory=33554432", "-C", "strip=symbols", "-o", out / "rust.wasm")
run("clang", "--target=" + target, "-Oz", "-ffreestanding", "-c", here / "engine.c", "-o", out / "c.o")
sysroot = Path(run("rustc", "--print", "sysroot").strip())
arch = next(s.split()[1] for s in run("rustc", "-vV").splitlines() if s.startswith("host: "))
linker = sysroot / "lib" / "rustlib" / arch / "bin" / "rust-lld"
run(linker, "-flavor", "wasm", "--no-entry", "--max-memory=33554432", "--export-memory",
    "--export=cell_node_v2_abi_version", "--export=cell_node_v2_alloc", "--export=cell_node_v2_invoke",
    out / "c.o", "-o", out / "c.wasm", env=dict(os.environ, DYLD_LIBRARY_PATH=str(sysroot / "lib")))
pack = native["cell-function-pack"]
reports = []
for lang, description in [("rust", api), ("c", here / "engine.api.json")]:
    sealed = out / f"{lang}.sealed.wasm"
    run(pack, "seal-object", out / f"{lang}.wasm", description, sealed)
    report = json.loads(run(pack, "inspect", sealed))
    print(lang, report.pop("digest"))
    reports.append(report)
assert reports[0] == reports[1]

license_path = out / "license.txt"
license_path.write_text("Cell snapshot object QA fixture. No additional license or redistribution rights granted.\n")
for lang in ("rust", "c"):
    archive = out / f"{lang}.cellfn"
    run(pack, "pack", archive, "--license", f"license.txt={license_path}",
        "--module", f"code/engine.wasm={out / (lang + '.sealed.wasm')}")
    print(run(pack, "inspect", archive))
