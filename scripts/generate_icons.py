#!/usr/bin/env python3
"""Validate the canonical icon package and generate typed embedded references."""
import argparse
import hashlib
import json
import math
from pathlib import Path
import re
import subprocess
import xml.etree.ElementTree as ET

ROOT = Path(__file__).resolve().parent.parent
PACKS = (("cell", "builtin"), ("test", "fixtures"))
# These product entrypoints have completed the registered-icon migration.
# Legacy API examples and compatibility tests remain intentionally supported.
REGISTERED_UI = {
    "app/cell_editor/ui/cell_editor.eui.xml",
    *(f"frontend/{kind}/ui/inspector.eui.xml" for kind in ("blueprint", "ui", "scene")),
    *(f"arena/cell_{kind}_workbench/ui/cell_{kind}_workbench.eui.xml"
      for kind in ("blueprint", "ui", "scene")),
}

def unique_object(pairs):
    result = {}
    for key, value in pairs:
        assert key not in result, f"duplicate JSON field: {key}"
        result[key] = value
    return result

def fields(value, required, optional=()):
    assert isinstance(value, dict), "expected object"
    assert set(required) <= value.keys(), f"missing fields: {set(required) - value.keys()}"
    assert value.keys() <= set(required) | set(optional), f"unknown fields: {value.keys() - set(required) - set(optional)}"

def source_schema(source):
    fields(source, ("kind", "path"))
    assert source["kind"] in ("svg", "png")
    path = source["path"]
    assert isinstance(path, str) and re.fullmatch(r"[A-Za-z0-9_./-]+", path), "invalid embedded path"
    assert all(p not in ("", ".", "..") for p in path.split("/")), "invalid package path segment"

def validate_manifest(manifest):
    """Check runtime structural contracts before reading any source bytes."""
    fields(manifest, ("format_generation", "schema_id", "schema_version", "namespace", "icons"), ("aliases",))
    assert manifest["format_generation"] == "cell-baseline-1"
    assert manifest["schema_id"] == "cell.icon_pack"
    assert type(manifest["schema_version"]) is int and manifest["schema_version"] == 1
    assert re.fullmatch(r"[a-z0-9-]+", manifest["namespace"])
    assert isinstance(manifest["icons"], list)
    assert isinstance(manifest.get("aliases", {}), dict)
    assert len(manifest["icons"]) + len(manifest.get("aliases", {})) <= 4096
    for item in manifest["icons"]:
        fields(item, ("name", "category", "tags", "description", "license", "default_size", "color_mode", "source"), ("expected_view_box", "variants"))
        assert all(isinstance(item[k], str) for k in ("name", "category", "description", "license"))
        assert len(manifest["namespace"] + "/" + item["name"]) <= 160
        assert isinstance(item["tags"], list) and all(isinstance(t, str) for t in item["tags"])
        assert type(item["default_size"]) is int and 1 <= item["default_size"] <= 512
        assert item["color_mode"] in ("symbolic", "original")
        view_box = item.get("expected_view_box")
        if view_box is not None:
            assert isinstance(view_box, list) and len(view_box) == 4
            assert all(type(x) in (int, float) and math.isfinite(x) for x in view_box)
            assert view_box[2] > 0 and view_box[3] > 0
        source_schema(item["source"])
        assert isinstance(item.get("variants", []), list)
        sizes = set()
        for variant in item.get("variants", []):
            fields(variant, ("logical_size", "source"))
            size = variant["logical_size"]
            assert type(size) is int and 1 <= size <= 512 and size not in sizes
            sizes.add(size)
            source_schema(variant["source"])
            assert variant["source"]["kind"] == item["source"]["kind"]
    for alias, target in manifest.get("aliases", {}).items():
        assert isinstance(target, str)
        assert all(re.fullmatch(r"[a-z0-9-]+(?:/[a-z0-9-]+)*", key) for key in (alias, target))
        assert all(len(manifest["namespace"] + "/" + key) <= 160 for key in (alias, target))

def generate(pack_name):
    PACK = ROOT / "icons/packs" / pack_name
    manifest_text = (PACK / "manifest.json").read_text()
    assert len(manifest_text.encode()) <= 1024 * 1024
    manifest = json.loads(manifest_text, object_pairs_hook=unique_object)
    validate_manifest(manifest)
    namespace = manifest["namespace"]
    names, sources, groups, identifiers = set(), {}, {}, set()
    for item in manifest["icons"]:
        name = item["name"]
        assert re.fullmatch(r"[a-z][a-z0-9-]*/[a-z][a-z0-9-]*", name), f"generated names require category/name: {name}"
        assert name not in names, name
        names.add(name)
        assert item["license"] and item["category"]
        assert 0 < item["default_size"] <= 512
        assert item["color_mode"] in ("symbolic", "original")
        category, constant = name.split("/", 1)
        category = category.replace("-", "_")
        if category in {"self", "super", "crate", "type", "mod", "use", "fn", "pub", "ref", "loop", "match", "async", "await", "const", "static", "move", "impl", "trait", "enum", "struct", "in", "for", "where", "let", "if", "else", "true", "false", "as", "break", "continue", "return", "unsafe", "extern", "dyn"}:
            category = "icons_" + category
        constant = constant.replace("-", "_").upper()
        assert (category, constant) not in identifiers, f"Rust identifier collision: {name}"
        identifiers.add((category, constant))
        groups.setdefault(category, []).append((constant, namespace + "/" + name))
        for source in [item["source"]] + [v["source"] for v in item.get("variants", [])]:
            path = (PACK / source["path"]).resolve()
            assert path.is_relative_to(PACK) and path.is_file(), source
            data = path.read_bytes()
            assert len(data) <= 1024 * 1024, path
            if source["kind"] == "svg":
                svg = ET.fromstring(data)
                if source == item["source"] and item.get("expected_view_box"):
                    assert list(map(float, svg.attrib["viewBox"].replace(",", " ").split())) == item["expected_view_box"], path
            else:
                assert source["kind"] == "png" and data.startswith(b"\x89PNG\r\n\x1a\n"), path
            sources[source["path"]] = hashlib.sha256(data).hexdigest()
    aliases = manifest.get("aliases", {})
    for alias, target in aliases.items():
        assert alias not in names, f"alias conflicts with resource: {alias}"
        seen = {alias}
        while target in aliases:
            assert target not in seen and len(seen) < 16, f"alias cycle/depth: {alias}"
            seen.add(target)
            target = aliases[target]
        assert target in names, f"alias target missing: {alias} -> {target}"
    # Static XML resource keys in authored UI must exist; test strings are validated at runtime.
    known = {namespace + "/" + n for n in names}
    known.update(namespace + "/" + n for n in manifest.get("aliases", {}))
    for path in ROOT.glob("**/*.eui.xml"):
        if "target" in path.parts:
            continue
        xml = path.read_text()
        if path.relative_to(ROOT).as_posix() in REGISTERED_UI:
            assert not re.search(r'\bicon-path\s*=', xml), f"migrated product UI must use icon-ref: {path}"
        for key in re.findall(r'icon-ref="([^"]+)"', xml):
            assert not key.startswith(namespace + "/") or key in known, (path, key)
    lines = ["// @generated by scripts/generate_icons.py; do not edit.", "use crate::{IconError, IconPack, IconRef};"]
    for group, items in sorted(groups.items()):
        lines += [f"pub mod {group} {{", "use super::IconRef;"]
        for constant, key in sorted(items):
            lines += [f'pub const {constant}: IconRef = IconRef::from_static("{key}");']
        lines += ["}"]
    lines += ['pub fn pack() -> Result<IconPack, IconError> {', f'IconPack::from_manifest(include_str!("../packs/{pack_name}/manifest.json"), |path| {{', 'let bytes: &[u8] = match path {']
    for path, digest in sorted(sources.items()):
        lines += [f'// sha256: {digest}', f'"{path}" => include_bytes!("../packs/{pack_name}/{path}"),']
    lines += ['_ => return Err(IconError::Invalid(format!("unknown embedded source {path}"))),', '};', 'Ok(bytes.into())', '})', '}']
    text = "\n".join(lines) + "\n"
    formatted = subprocess.run(["rustfmt", "--edition", "2024", "--emit", "stdout"], input=text, text=True, capture_output=True, check=True).stdout
    return formatted

def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--check", action="store_true")
    args = parser.parse_args()
    for pack_name, module in PACKS:
        expected = generate(pack_name)
        output = ROOT / "icons/src" / f"{module}.rs"
        if args.check:
            if not output.exists() or output.read_text() != expected:
                raise SystemExit("Icon bindings are stale: run python3 scripts/generate_icons.py")
        else:
            output.write_text(expected)
            print(f"Generated icons/src/{module}.rs")
    if args.check:
        print("Icon manifests, sources, static references and generated bindings are synchronized.")

if __name__ == "__main__":
    main()
