#!/usr/bin/env python3
"""校验 cell_content/ 外部内容清单、文件完整性、魔数、LFS 状态与 SHA-256。"""

import gzip
import hashlib
import json
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
CONTENT_ROOT = ROOT / "cell_content"
LFS_PREFIX = b"version https://git-lfs.github.com/spec/v1"
IMAGE_MAGIC = (b"\x89PNG\r\n\x1a\n", b"\xff\xd8\xff", b"RIFF")
ZIP_MAGIC = (b"PK\x03\x04", b"PK\x05\x06")


def fail(msg: str) -> None:
    print(f"[validate_content] ERROR: {msg}", file=sys.stderr)
    sys.exit(1)


def safe_resolve(base: Path, rel: str, *, expect_dir: bool = False) -> Path:
    if not rel or "\\" in rel or rel.startswith("/") or ".." in Path(rel).parts:
        fail(f"invalid relative path '{rel}' under {base}")
    target = (base / rel).resolve()
    base_resolved = base.resolve()
    try:
        target.relative_to(base_resolved)
    except ValueError:
        fail(f"path '{rel}' escapes {base_resolved}")
    if expect_dir:
        if not target.is_dir():
            fail(f"missing directory: {target}")
    elif not target.is_file():
        fail(f"missing file: {target}")
    return target


def verify_image_file(base: Path, rel: str) -> None:
    path = safe_resolve(base, rel)
    head = path.read_bytes()[:64]
    if head.startswith(LFS_PREFIX):
        fail(f"unresolved Git LFS pointer: {path}")
    if not any(head.startswith(m) for m in IMAGE_MAGIC):
        fail(f"unexpected image magic for {path}: {head[:8]!r}")


def verify_file(
    base: Path,
    rel: str,
    expected_bytes: int,
    expected_sha256: str,
    magic: tuple[bytes, ...] | None = None,
) -> None:
    path = safe_resolve(base, rel)
    data = path.read_bytes()
    if data.startswith(LFS_PREFIX):
        fail(f"unresolved Git LFS pointer: {path}")
    if len(data) != expected_bytes:
        fail(f"size mismatch for {path}: expected {expected_bytes}, got {len(data)}")
    actual_sha = hashlib.sha256(data).hexdigest()
    if actual_sha != expected_sha256.lower():
        fail(f"sha256 mismatch for {path}: expected {expected_sha256}, got {actual_sha}")
    if magic is not None and not any(data.startswith(m) for m in magic):
        fail(f"unexpected file magic for {path}: {data[:8]!r}")


def validate_content_root(content_root: Path = CONTENT_ROOT) -> None:
    manifest_path = content_root / "manifest.json"
    if not manifest_path.is_file():
        fail(f"root manifest missing: {manifest_path}")
    root = json.loads(manifest_path.read_text(encoding="utf-8"))
    if root.get("schema") != 1:
        fail(f"unsupported root schema: {root.get('schema')}")

    # 1. Runtime fonts
    fonts_manifest_path = safe_resolve(content_root, root["runtime_fonts"])
    fonts_manifest = json.loads(fonts_manifest_path.read_text(encoding="utf-8"))
    if fonts_manifest.get("schema") != 1:
        fail("unsupported fonts manifest schema")
    fonts_dir = fonts_manifest_path.parent
    for entry in fonts_manifest.get("fonts", []):
        verify_file(
            fonts_dir,
            entry["path"],
            entry["bytes"],
            entry["sha256"],
            magic=(b"\x00\x01\x00\x00", b"OTTO", b"true", b"ttcf"),
        )

    # 2. Runtime environments
    env_manifest_path = safe_resolve(content_root, root["runtime_environments"])
    env_manifest = json.loads(env_manifest_path.read_text(encoding="utf-8"))
    if env_manifest.get("schema") != 1:
        fail("unsupported environments manifest schema")
    env_dir = env_manifest_path.parent
    for entry in env_manifest.get("environments", []):
        verify_file(
            env_dir,
            entry["hdr_path"],
            entry["bytes"],
            entry["sha256"],
            magic=(b"#?RADIANCE", b"#?RGBE"),
        )

    # 3. Declared engine_content pack (once declared in root manifest, must exist and be valid)
    engine_rel = root.get("engine_content")
    if engine_rel is not None:
        validate_pack(safe_resolve(content_root, engine_rel))

    # 4. Declared starter packs directory
    starter_rel = root.get("starter_packs_dir")
    if starter_rel is not None:
        starter_dir = safe_resolve(content_root, starter_rel, expect_dir=True)
        for pack_dir in sorted(starter_dir.iterdir()):
            pack_json = pack_dir / "pack.json"
            if pack_dir.is_dir() and pack_json.is_file():
                validate_pack(pack_json)

    # 5. Declared templates index
    tpl_rel = root.get("templates_index")
    if tpl_rel is not None:
        validate_project_catalog(safe_resolve(content_root, tpl_rel), "template")

    # 6. Declared samples index
    smp_rel = root.get("samples_index")
    if smp_rel is not None:
        validate_project_catalog(safe_resolve(content_root, smp_rel), "sample")

    print(f"[validate_content] OK ({content_root})")


def validate_pack(pack_json_path: Path) -> None:
    pack = json.loads(pack_json_path.read_text(encoding="utf-8"))
    if pack.get("schema") != 1:
        fail(f"unsupported pack schema in {pack_json_path}")
    pack_dir = pack_json_path.parent
    verify_file(
        pack_dir,
        pack["package_file"],
        pack["package_bytes"],
        pack["package_sha256"],
        magic=(b"\x1f\x8b",),
    )
    pkg_path = safe_resolve(pack_dir, pack["package_file"])
    with gzip.open(pkg_path, "rb") as gz:
        inner = gz.read(8)
    if inner != b"CELLPKB1":
        fail(f"unexpected CELLPKB1 inner magic for {pkg_path}: {inner!r}")
    for entry in pack.get("entries", []):
        thumb = entry.get("thumbnail")
        if thumb:
            verify_image_file(pack_dir, thumb)


def validate_project_catalog(index_path: Path, kind: str) -> None:
    index = json.loads(index_path.read_text(encoding="utf-8"))
    if index.get("schema") != 1:
        fail(f"unsupported {kind} index schema in {index_path}")
    base_dir = index_path.parent
    for rel in index.get("items", []):
        item_path = safe_resolve(base_dir, rel)
        item = json.loads(item_path.read_text(encoding="utf-8"))
        if item.get("schema") != 1:
            fail(f"unsupported {kind} schema in {item_path}")
        item_dir = item_path.parent
        cover = item.get("cover")
        if cover:
            verify_image_file(item_dir, cover)
        avail = item.get("availability", {})
        if avail.get("mode") == "bundled":
            verify_file(
                item_dir,
                avail["project_file"],
                avail["bytes"],
                avail["sha256"],
                magic=ZIP_MAGIC,
            )


if __name__ == "__main__":
    target = Path(sys.argv[1]) if len(sys.argv) > 1 else CONTENT_ROOT
    validate_content_root(target)
