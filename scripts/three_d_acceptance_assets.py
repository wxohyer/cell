#!/usr/bin/env python3
"""Prepare pinned, unmodified data assets for Cell's macOS/Metal acceptance.

Uses only the Python standard library. This checks hashes and source structure;
it does not run Khronos Validator, import into Cell, or establish render quality.
Run again to reuse exact files, or pass --verify-only for an offline check.
"""

import argparse
import datetime
import hashlib
import json
import os
from pathlib import Path
import re
import struct
import sys
import tempfile
import time
import urllib.parse
import urllib.request


ROOT = Path(__file__).resolve().parent.parent
DEFAULT_OUTPUT = ROOT / "exports/engine-courseware-acceptance"
KHRONOS_COMMIT = "90d7ede14c7e280af263824604b427a1ca02cb66"
RAW_BASE = (
    "https://raw.githubusercontent.com/KhronosGroup/glTF-Sample-Assets/"
    + KHRONOS_COMMIT + "/"
)
MODELS = (
    "MetalRoughSpheresNoTextures", "BoomBox", "BoxAnimated",
    "InterpolationTest", "RiggedSimple", "Fox",
)
CC0 = "https://creativecommons.org/publicdomain/zero/1.0/legalcode"
CC_BY = "https://creativecommons.org/licenses/by/4.0/legalcode"
ALLOWED_HOSTS = {"raw.githubusercontent.com", "dl.polyhaven.org"}
MAX_TOTAL_BYTES = 32 * 1024 * 1024
MAX_JSON_BYTES = 2 * 1024 * 1024
DOWNLOAD_SECONDS = 120

# Exact upstream bytes, including each model's original README and legal texts.
# Updating any entry is an explicit source-baseline change, never automatic.
PIN_BYTES = {
    "MetalRoughSpheresNoTextures/MetalRoughSpheresNoTextures.glb": (291316, "5e677f260ec0f366967a6e9545de2f3dab2a160e307b9bcb9d050cd2028f63f8"),
    "MetalRoughSpheresNoTextures/README.md": (1218, "098845806e1c120cbbdb7c05c0cf4d78d577a1eb62c8eb375cd1218d211bee79"),
    "BoomBox/BoomBox.glb": (10614184, "f8b918445ebdd006768232205a62f5182d2208ca57f84c6ccc084943c0bc8f15"),
    "BoomBox/README.md": (1000, "4a0ba4006d903b85dea52788053399d835b22ebb3ab4b1e305ccee103d7b2271"),
    "BoxAnimated/BoxAnimated.glb": (11944, "ad0d18d9a21df0d7c2bd3890e60ce69d60d39a55d9b82bacea7e77ac9e583839"),
    "BoxAnimated/README.md": (2013, "52304c247888cc8a0acd4b97a3e779a47f23adf04e8b17871fe2b12868604b25"),
    "InterpolationTest/InterpolationTest.glb": (7952, "a86eb331b4a083715e75fe19a1f747eac5692d5b9ff120f1eaa457c23ba72bca"),
    "InterpolationTest/README.md": (1014, "f36e31abc6048c6f03fcc3f940e37c65609c632bddb89c673505ccff70f30edf"),
    "RiggedSimple/RiggedSimple.glb": (15104, "3a79dabb67bb0cd598a18d08b954d9d357c27c30672f82ef5d3f4e7fe6ca3401"),
    "RiggedSimple/README.md": (917, "7fd42e0fee9302eaaac8dd9eb82cd16e7beb4699e1d08480c8fd4a19ad01c257"),
    "Fox/Fox.glb": (162852, "d97044e701822bac5a62696459b27d7b375aada5de8574ed4362edbba94771f7"),
    "Fox/README.md": (1782, "cf767a7943b12f3af0ea14a1b18947a45ed7a03c3e722678df33854d97df0f88"),
    "LICENSES/CC0-1.0.txt": (6533, "a43fc2004d1e073f1107a1f6146664d08dae6cea93cb828742a4bec6da828e91"),
    "LICENSES/CC-BY-4.0.txt": (13034, "c8041334a99cb48852b2139253cbde5f8ac87e27f124aed51223e0d5bf0080eb"),
    "StudioSmall09/studio_small_09_1k.hdr": (1615248, "e7cfda5f4e98e623db12b8bfd0184e048488e4855d9c83e2751fb44a32e80c45"),
}


def pinned_files():
    result = {}
    for relative, (size, digest) in PIN_BYTES.items():
        directory, filename = relative.split("/")
        if directory == "LICENSES":
            url = RAW_BASE + relative
        elif directory == "StudioSmall09":
            url = "https://dl.polyhaven.org/file/ph-assets/HDRIs/hdr/1k/" + filename
        else:
            folder = "glTF-Binary/" if filename.endswith(".glb") else ""
            url = RAW_BASE + f"Models/{directory}/{folder}{filename}"
        result[relative] = {"url": url, "size_bytes": size, "sha256": digest}
    return result


PINS = pinned_files()


class AssetError(RuntimeError):
    """A bounded download, checksum, or declared-profile check failed."""


def require(condition, message):
    if not condition:
        raise AssetError(message)


def utc_now():
    return datetime.datetime.now(datetime.timezone.utc).isoformat(timespec="seconds")


def encode_json(value):
    return (json.dumps(value, ensure_ascii=False, indent=2) + "\n").encode()


def unique_object(pairs):
    result = {}
    for key, value in pairs:
        require(key not in result, f"duplicate JSON key: {key}")
        result[key] = value
    return result


def decode_json(data):
    require(len(data) <= MAX_JSON_BYTES, "JSON byte budget exceeded")
    def invalid_number(value):
        raise AssetError(f"non-finite JSON number: {value}")
    return json.loads(data, object_pairs_hook=unique_object, parse_constant=invalid_number)


def checked_path(root, relative):
    parts = Path(relative).parts
    require(parts and not Path(relative).is_absolute(), "expected relative output path")
    require(all(part not in (".", "..") for part in parts), "unsafe output path")
    current = root
    require(not current.is_symlink(), f"output root is a symlink: {root}")
    for part in parts:
        current = current / part
        require(not current.is_symlink(), f"refusing symlink: {current}")
    return current


def check_file(path, size, digest):
    require(path.is_file() and not path.is_symlink(), f"missing regular file: {path}")
    require(path.stat().st_size == size, f"size mismatch; preserving existing file: {path}")
    h = hashlib.sha256()
    with path.open("rb") as source:
        for chunk in iter(lambda: source.read(65536), b""):
            h.update(chunk)
    require(h.hexdigest() == digest, f"SHA256 mismatch; preserving existing file: {path}")


def create_identical_or_new(path, data):
    """Publish without replacing an existing file, including a concurrent writer."""
    path.parent.mkdir(parents=True, exist_ok=True)
    if path.exists():
        check_file(path, len(data), hashlib.sha256(data).hexdigest())
        return False
    with tempfile.NamedTemporaryFile(dir=path.parent, prefix=".asset-", delete=False) as out:
        temporary = Path(out.name)
        try:
            out.write(data)
            out.flush()
            os.fsync(out.fileno())
        except BaseException:
            temporary.unlink(missing_ok=True)
            raise
    try:
        try:
            os.link(temporary, path)
            return True
        except FileExistsError:
            check_file(path, len(data), hashlib.sha256(data).hexdigest())
            return False
    finally:
        temporary.unlink(missing_ok=True)


def validate_url(url):
    parsed = urllib.parse.urlsplit(url)
    require(parsed.scheme == "https" and parsed.hostname in ALLOWED_HOSTS,
            f"unapproved download origin: {url}")
    require(not parsed.username and not parsed.password and parsed.port in (None, 443),
            "credentials or nonstandard port in source URL")


class SourceRedirectHandler(urllib.request.HTTPRedirectHandler):
    max_redirections = 3
    max_repeats = 1

    def redirect_request(self, req, fp, code, msg, headers, newurl):
        validate_url(newurl)
        return super().redirect_request(req, fp, code, msg, headers, newurl)


def download(path, pin):
    validate_url(pin["url"])
    deadline = time.monotonic() + DOWNLOAD_SECONDS
    opener = urllib.request.build_opener(SourceRedirectHandler())
    request = urllib.request.Request(pin["url"], headers={
        "User-Agent": "Cell-3D-acceptance-assets/1.0", "Accept-Encoding": "identity",
    })
    data = bytearray()
    with opener.open(request, timeout=30) as response:
        require(response.status == 200, f"unexpected HTTP status: {response.status}")
        validate_url(response.geturl())
        length = response.headers.get("Content-Length")
        if length is not None:
            require(int(length) == pin["size_bytes"], "upstream Content-Length changed")
        require(response.headers.get("Content-Encoding", "identity") == "identity",
                "unexpected HTTP content encoding")
        while True:
            require(time.monotonic() < deadline, "download time budget exceeded")
            chunk = response.read(min(65536, pin["size_bytes"] + 1 - len(data)))
            if not chunk:
                break
            data.extend(chunk)
            require(len(data) <= pin["size_bytes"], "download size budget exceeded")
    require(len(data) == pin["size_bytes"], "truncated download")
    require(hashlib.sha256(data).hexdigest() == pin["sha256"], "download SHA256 mismatch")
    create_identical_or_new(path, data)
    return utc_now()


def inspect_glb(data):
    require(20 <= len(data) <= MAX_TOTAL_BYTES, "GLB size outside inspection budget")
    magic, version, length = struct.unpack_from("<III", data)
    require(magic == 0x46546C67 and version == 2, "expected GLB version 2")
    require(length == len(data), "GLB declared length differs from actual bytes")
    chunks = []
    offset = 12
    while offset < length:
        require(offset + 8 <= length, "truncated GLB chunk header")
        size, kind = struct.unpack_from("<II", data, offset)
        offset += 8
        require(size % 4 == 0 and offset + size <= length, "invalid GLB chunk size")
        chunks.append((kind, data[offset:offset + size]))
        require(len(chunks) <= 8, "GLB chunk count budget exceeded")
        offset += size
    require(chunks and chunks[0][0] == 0x4E4F534A, "first GLB chunk must be JSON")
    require(sum(k == 0x4E4F534A for k, _ in chunks) == 1, "multiple GLB JSON chunks")
    require(sum(k == 0x004E4942 for k, _ in chunks) <= 1, "multiple GLB BIN chunks")
    document = decode_json(chunks[0][1])
    require(document.get("asset", {}).get("version") == "2.0", "glTF asset version differs")
    binary_size = next((len(v) for k, v in chunks if k == 0x004E4942), 0)
    buffers = document.get("buffers", [])
    require(len(buffers) == 1 and "uri" not in buffers[0], "expected one embedded buffer")
    declared_size = buffers[0].get("byteLength", -1)
    require(isinstance(declared_size, int) and 0 <= binary_size - declared_size <= 3,
            "GLB BIN length does not match embedded buffer")
    for view in document.get("bufferViews", []):
        start, size = view.get("byteOffset", 0), view.get("byteLength", -1)
        require(view.get("buffer") == 0 and isinstance(start, int) and isinstance(size, int)
                and start >= 0 and size >= 0 and start + size <= declared_size,
                "bufferView extends outside embedded buffer")
    require(all("uri" not in item for item in document.get("images", [])),
            "external images violate the self-contained fixture profile")
    nodes, meshes = document.get("nodes", []), document.get("meshes", [])
    require(len(nodes) <= 10000 and len(meshes) <= 10000, "GLB object budget exceeded")
    primitives = [p for mesh in meshes for p in mesh.get("primitives", [])]
    skins = document.get("skins", [])
    animations = []
    for clip in document.get("animations", []):
        channels, samplers = clip.get("channels", []), clip.get("samplers", [])
        animations.append({
            "name": clip.get("name"), "channel_count": len(channels),
            "target_paths": sorted({c["target"]["path"] for c in channels}),
            "interpolations": sorted({s.get("interpolation", "LINEAR") for s in samplers}),
        })
    materials = document.get("materials", [])
    texture_roles = []
    for material in materials:
        pbr = material.get("pbrMetallicRoughness", {})
        texture_roles.extend(k for k in ("baseColorTexture", "metallicRoughnessTexture") if k in pbr)
        texture_roles.extend(k for k in ("normalTexture", "occlusionTexture", "emissiveTexture")
                             if k in material)
    return {
        "glb_version": version, "json_bytes": len(chunks[0][1]), "binary_bytes": binary_size,
        "scene_count": len(document.get("scenes", [])), "node_count": len(nodes),
        "mesh_count": len(meshes), "primitive_count": len(primitives),
        "material_count": len(materials), "image_count": len(document.get("images", [])),
        "texture_count": len(document.get("textures", [])),
        "texture_roles": sorted(set(texture_roles)),
        "skin_count": len(skins), "joint_counts": [len(s.get("joints", [])) for s in skins],
        "animation_count": len(animations), "animations": animations,
        "max_morph_targets_per_primitive": max((len(p.get("targets", [])) for p in primitives), default=0),
        "vertex_attributes": sorted({a for p in primitives for a in p.get("attributes", {})}),
        "extensions_used": document.get("extensionsUsed", []),
        "extensions_required": document.get("extensionsRequired", []),
        "light_types": [l.get("type") for l in document.get("extensions", {})
                        .get("KHR_lights_punctual", {}).get("lights", [])],
        "all_resources_embedded": True,
    }


def check_profile(model, facts):
    skin_count, joints, clips = {
        "MetalRoughSpheresNoTextures": (0, [], 0), "BoomBox": (0, [], 0),
        "BoxAnimated": (0, [], 1), "InterpolationTest": (0, [], 9),
        "RiggedSimple": (1, [2], 1), "Fox": (1, [24], 3),
    }[model]
    require((facts["skin_count"], facts["joint_counts"], facts["animation_count"])
            == (skin_count, joints, clips), f"unexpected skin/animation profile: {model}")
    require(facts["max_morph_targets_per_primitive"] == 0 and not facts["light_types"]
            and not facts["extensions_required"], f"unexpected morph/lights/extensions: {model}")
    if model == "BoomBox":
        require(set(facts["texture_roles"]) == {
            "baseColorTexture", "metallicRoughnessTexture", "normalTexture",
            "occlusionTexture", "emissiveTexture",
        }, "BoomBox does not expose all five expected PBR texture roles")
    if model == "Fox":
        require([c["name"] for c in facts["animations"]] == ["Survey", "Walk", "Run"],
                "unexpected Fox clip names or order")
    if model == "InterpolationTest":
        actual = {(tuple(c["target_paths"]), tuple(c["interpolations"])) for c in facts["animations"]}
        expected = {((p,), (i,)) for p in ("translation", "rotation", "scale")
                    for i in ("STEP", "LINEAR", "CUBICSPLINE")}
        require(actual == expected, "InterpolationTest is missing a TRS/interpolation combination")


def inspect_hdr(data):
    require(data.startswith((b"#?RADIANCE\n", b"#?RGBE\n")), "invalid Radiance HDR signature")
    header = data[:65536]
    require(b"FORMAT=32-bit_rle_rgbe" in header, "unexpected Radiance HDR encoding")
    match = re.search(rb"\n-Y (\d+) \+X (\d+)\n", header)
    require(match is not None, "missing or unsupported Radiance HDR resolution")
    height, width = (int(v) for v in match.groups())
    require(0 < width <= 2048 and 0 < height <= 1024, "1K HDR dimension budget exceeded")
    return {"format": "Radiance RGBE", "width": width, "height": height,
            "pixel_decode": "not performed; pinned bytes and header checked"}


def licenses_for(model):
    if model == "Fox":
        return [
            {"authors": ["PixelMannen"], "work": "model", "spdx": "CC0-1.0", "url": CC0},
            {"authors": ["tomkranis"], "work": "rigging and animation", "spdx": "CC-BY-4.0", "url": CC_BY},
            {"authors": ["@AsoboStudio", "@scurest"], "work": "glTF conversion", "spdx": "CC-BY-4.0", "url": CC_BY},
        ]
    author, spdx, url = {
        "MetalRoughSpheresNoTextures": ("Krill Gavrilov; CAD generated with Open CASCADE Technology", "CC0-1.0", CC0),
        "BoomBox": ("Microsoft", "CC0-1.0", CC0),
        "BoxAnimated": ("Cesium", "CC-BY-4.0", CC_BY),
        "InterpolationTest": ("Khronos", "CC0-1.0", CC0),
        "RiggedSimple": ("Cesium", "CC-BY-4.0", CC_BY),
        "StudioSmall09": ("Sergej Majboroda / Poly Haven", "CC0-1.0", CC0),
    }[model]
    return [{"authors": [author], "work": "source asset", "spdx": spdx, "url": url}]


def make_manifest(sources, prepared_at, receipts):
    assets = []
    projects = {
        "MetalRoughSpheresNoTextures": "03-pbr-materials.cell", "BoomBox": "03-pbr-materials.cell",
        "BoxAnimated": "05-node-animation.cell", "InterpolationTest": "05-node-animation.cell",
        "RiggedSimple": "06-skeletal-animation.cell", "Fox": "06-skeletal-animation.cell",
    }
    for model in MODELS:
        relative = f"{model}/{model}.glb"
        facts = inspect_glb(checked_path(sources, relative).read_bytes())
        check_profile(model, facts)
        assets.append({
            "id": model, "intended_project": projects[model],
            "source_page": f"https://github.com/KhronosGroup/glTF-Sample-Assets/blob/{KHRONOS_COMMIT}/Models/{model}/README.md",
            "path": "sources/" + relative, **PINS[relative],
            "downloaded_at_utc": receipts[relative]["downloaded_at_utc"],
            "readme_path": f"sources/{model}/README.md", "licenses": licenses_for(model),
            "modifications": "none; exact upstream bytes", "structure": facts,
        })
    relative = "StudioSmall09/studio_small_09_1k.hdr"
    assets.append({
        "id": "StudioSmall09", "intended_project": "03-pbr-materials.cell",
        "source_page": "https://polyhaven.com/a/studio_small_09",
        "license_evidence_page": "https://polyhaven.com/license",
        "path": "sources/" + relative, **PINS[relative], "licenses": licenses_for("StudioSmall09"),
        "downloaded_at_utc": receipts[relative]["downloaded_at_utc"],
        "modifications": "none; exact upstream bytes",
        "structure": inspect_hdr(checked_path(sources, relative).read_bytes()),
    })
    return {
        "schema": "cell.three-d-acceptance-assets.v1", "prepared_at_utc": prepared_at,
        "target_validation_platform": "macOS + Metal + WebGPU/wasm32",
        "khronos_repository": "https://github.com/KhronosGroup/glTF-Sample-Assets",
        "khronos_commit": KHRONOS_COMMIT,
        "download_receipts_path": "sources/download-lock.json",
        "source_status": "SHA256, byte length, container/header and declared profile checked",
        "not_verified": ["Khronos Validator", "decoded texture/accessor values", "Cell import",
                         "Project save/reopen", "Metal rendering", "native interaction", "visual acceptance"],
        "file_count": len(PINS), "total_source_bytes": sum(p["size_bytes"] for p in PINS.values()),
        "files": [{"path": "sources/" + path, **pin} for path, pin in PINS.items()],
        "assets": assets,
    }


def source_readme():
    lines = [
        "# 内燃机课件验收：原始测试资源", "",
        "本目录由 `scripts/three_d_acceptance_assets.py` 准备，属于验收来源缓存。",
        "目标平台为 macOS + Metal 与 WebGPU/wasm32。这里没有创建 Cell 项目，也不代表 Cell 已导入或渲染通过。", "",
        f"Khronos 来源固定到 `{KHRONOS_COMMIT}`；所有 GLB/HDR 保持上游原字节。",
        "完整 URL、SHA256、字节数、准备日期和实际 GLB 结构见 `../asset-manifest.json`。",
        "逐文件下载日期见 `download-lock.json`；预先存在且没有下载凭据的同哈希文件日期记为 null。",
        "运行同一脚本可重复准备；`--verify-only` 离线校验。已有不同内容会拒绝，不会覆盖。", "",
        "原始模型 README 含作者与许可说明；完整 CC0/CC BY 文本保留在 `LICENSES/`。",
        "以下署名不取代原始 README；分发这些模型时须一起保留相应署名、许可链接和改动说明。", "",
    ]
    for model in (*MODELS, "StudioSmall09"):
        credit = "; ".join(f"{', '.join(x['authors'])} ({x['work']}, {x['spdx']})" for x in licenses_for(model))
        lines.append(f"- **{model}**：{credit}。原始资产未修改。")
    lines += ["", "Studio Small 09 来源：https://polyhaven.com/a/studio_small_09；",
              "资产许可依据：https://polyhaven.com/license。未复制官网预览图作为图像真值。", "",
              "尚未执行 Khronos Validator、图片/顶点完整解码、Cell 导入、保存重开、Metal 渲染或目视验收。", ""]
    return "\n".join(lines).encode()


def prepare(output, verify_only=False):
    require(len(PINS) == 15, "asset lock must contain exactly 15 reviewed source files")
    require(sum(p["size_bytes"] for p in PINS.values()) <= MAX_TOTAL_BYTES, "total source budget exceeded")
    sources = checked_path(output, "sources")
    manifest_path = checked_path(output, "asset-manifest.json")
    previous = decode_json(manifest_path.read_bytes()) if manifest_path.exists() else None
    prepared_at = previous.get("prepared_at_utc") if previous else utc_now()
    require(isinstance(prepared_at, str), "manifest preparation date is missing")
    receipt_path = checked_path(sources, "download-lock.json")
    receipt_document = decode_json(receipt_path.read_bytes()) if receipt_path.exists() else None
    receipts = {}
    if receipt_document:
        require(receipt_document.get("khronos_commit") == KHRONOS_COMMIT, "download receipt commit mismatch")
        for receipt in receipt_document["files"]:
            name = receipt["path"]
            require(name in PINS and name not in receipts, "unknown or repeated download receipt")
            require(all(receipt.get(k) == v for k, v in PINS[name].items()), "download receipt pin mismatch")
            require(receipt.get("downloaded_at_utc") is None or isinstance(receipt["downloaded_at_utc"], str),
                    "invalid download receipt date")
            receipts[name] = receipt
        require(set(receipts) == set(PINS), "incomplete existing download receipt")
    # Check all existing files before any network or output mutation.
    missing = []
    for relative, pin in PINS.items():
        path = checked_path(sources, relative)
        if path.exists():
            check_file(path, pin["size_bytes"], pin["sha256"])
        else:
            missing.append((relative, path, pin))
    require(not verify_only or not missing, f"offline verification: {len(missing)} missing source files")
    dates = {}
    for relative, path, pin in missing:
        dates[relative] = download(path, pin)
        print(f"downloaded {path.name} ({pin['size_bytes']} bytes)", flush=True)
    if not receipt_document:
        receipts = {relative: {"path": relative, **pin, "downloaded_at_utc": dates.get(relative)}
                    for relative, pin in PINS.items()}
        receipt_document = {"khronos_commit": KHRONOS_COMMIT, "files": list(receipts.values())}
    manifest = make_manifest(sources, prepared_at, receipts)
    manifest_data = encode_json(manifest)
    readme = checked_path(sources, "README.md")
    outputs = ((receipt_path, encode_json(receipt_document)), (manifest_path, manifest_data), (readme, source_readme()))
    # Refuse edited reports before creating any new report.
    for path, data in outputs:
        if path.exists():
            check_file(path, len(data), hashlib.sha256(data).hexdigest())
    for path, data in outputs:
        if verify_only:
            check_file(path, len(data), hashlib.sha256(data).hexdigest())
        else:
            create_identical_or_new(path, data)
    print(json.dumps({"status": "source preparation verified", "assets": len(manifest["assets"]),
                      "downloaded_files": len(missing), "reused_files": len(PINS) - len(missing),
                      "total_source_bytes": manifest["total_source_bytes"],
                      "manifest": str(manifest_path), "cell_import_and_render": "not tested"}, ensure_ascii=False))


def self_test():
    """Offline regressions for source preservation and hostile/truncated input."""
    import io
    from unittest import mock

    passed = []

    def rejected(operation):
        try:
            operation()
        except AssetError:
            return
        raise AssertionError("expected an AssetError")

    with tempfile.TemporaryDirectory(prefix="cell-3d-asset-check-") as temporary:
        root = Path(temporary)
        target = root / "preserved.bin"
        require(create_identical_or_new(target, b"original"), "first create failed")
        before = target.stat().st_mtime_ns
        require(not create_identical_or_new(target, b"original"), "identical file was replaced")
        rejected(lambda: create_identical_or_new(target, b"different"))
        require(target.read_bytes() == b"original" and target.stat().st_mtime_ns == before,
                "existing bytes or mtime were changed")
        passed.append("identical reuse and differing-file preservation")

        (root / "linked").symlink_to(root, target_is_directory=True)
        rejected(lambda: checked_path(root, "linked/preserved.bin"))
        rejected(lambda: checked_path(root, "../escape"))
        passed.append("symlink and parent traversal rejection")

        raw = encode_json({"asset": {"version": "2.0"}, "buffers": [{"byteLength": 4}]})
        raw += b" " * (-len(raw) % 4)
        glb = (struct.pack("<III", 0x46546C67, 2, 32 + len(raw))
               + struct.pack("<II", len(raw), 0x4E4F534A) + raw
               + struct.pack("<II", 4, 0x004E4942) + b"\0" * 4)
        require(inspect_glb(glb)["binary_bytes"] == 4, "minimal GLB inspection failed")
        rejected(lambda: inspect_glb(glb[:-1]))
        broken = bytearray(glb)
        struct.pack_into("<I", broken, 12, 0xFFFFFFFC)
        rejected(lambda: inspect_glb(broken))
        rejected(lambda: decode_json(b'{"asset": 1, "asset": 2}'))
        rejected(lambda: decode_json(b'{"value": NaN}'))
        rejected(lambda: check_profile("Fox", inspect_glb(glb)))
        passed.append("truncated/oversized GLB, duplicate JSON, non-finite data and profile rejection")

        class Response(io.BytesIO):
            status = 200
            headers = {}

            def geturl(self):
                return "https://raw.githubusercontent.com/fixture.glb"

        pin = {"url": "https://raw.githubusercontent.com/fixture.glb", "size_bytes": 3,
               "sha256": hashlib.sha256(b"abc").hexdigest()}
        output = root / "download.bin"
        with mock.patch("urllib.request.build_opener") as opener:
            opener.return_value.open.return_value = Response(b"abd")
            rejected(lambda: download(output, pin))
            require(not output.exists(), "checksum failure published a file")
            opener.return_value.open.return_value = Response(b"abcd")
            rejected(lambda: download(output, pin))
            require(not output.exists(), "over-budget download published a file")
            opener.return_value.open.return_value = Response(b"abc")
            download(output, pin)
            require(output.read_bytes() == b"abc", "valid bounded download was not published")
        passed.append("bounded download, checksum rejection and publish-after-verification")

        cache = root / "bad-cache"
        relative, pin = next(iter(PINS.items()))
        corrupt = cache / "sources" / relative
        corrupt.parent.mkdir(parents=True)
        bad_bytes = b"\0" * pin["size_bytes"]
        corrupt.write_bytes(bad_bytes)
        with mock.patch("urllib.request.build_opener", side_effect=AssertionError("unexpected network")):
            rejected(lambda: prepare(cache))
            require(corrupt.read_bytes() == bad_bytes, "corrupt cache was overwritten")
            missing = root / "missing-cache"
            rejected(lambda: prepare(missing, verify_only=True))
            require(not missing.exists(), "offline missing-file check created output")
        passed.append("bad cache fails before network and offline mode writes nothing")
    print(json.dumps({"self_test": "passed", "checks": passed, "network": "not used"}))


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--output", type=Path, default=DEFAULT_OUTPUT,
                        help="new acceptance output directory (existing different bytes are refused)")
    mode = parser.add_mutually_exclusive_group()
    mode.add_argument("--verify-only", action="store_true", help="check all pinned data offline; write nothing")
    mode.add_argument("--self-test", action="store_true", help="run offline preservation and bounded-input regressions")
    args = parser.parse_args()
    try:
        if args.self_test:
            self_test()
        else:
            prepare(args.output.absolute(), args.verify_only)
    except (AssetError, OSError, ValueError, KeyError, TypeError, RecursionError) as error:
        print(f"asset preparation failed: {error}", file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())
