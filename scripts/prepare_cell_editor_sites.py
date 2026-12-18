#!/usr/bin/env python3
"""Adapt a finished Trunk export to Sites' 25 MiB static asset limit.

The browser decompresses the unchanged wasm bytes before wasm-bindgen initializes.
This is a hosting transport adapter; it never edits Rust, project data or permissions.
Run only against disposable build output, before packaging/committing the Site.
"""
from __future__ import annotations

import argparse
import base64
import gzip
import hashlib
import json
from pathlib import Path
import re
from urllib.parse import urlsplit

LIMIT = 25 * 1024 * 1024


def prepare(directory: Path, *, public_url: str = "/", max_bytes: int = LIMIT) -> dict[str, object]:
    directory = directory.resolve(strict=True)
    entry = directory / "index.html"
    html = entry.read_text(encoding="utf-8")
    pattern = r"const wasm = await init\(\{ module_or_path: (['\"])([^'\"]+\.wasm)\1 \}\);"
    matches = list(re.finditer(pattern, html))
    if len(matches) != 1:
        raise ValueError("Expected exactly one unmodified Trunk wasm bootstrap")
    match = matches[0]
    url = match.group(2)
    parsed = urlsplit(url)
    if parsed.scheme or parsed.netloc or parsed.query or parsed.fragment:
        raise ValueError("Only a local Trunk wasm URL is supported")
    prefix = "/" + public_url.strip("/") + "/" if public_url.strip("/") else "/"
    path_str = parsed.path
    if prefix != "/" and path_str.startswith(prefix):
        relative = path_str[len(prefix):]
    else:
        relative = path_str.lstrip("/")
    raw_path = (directory / relative).resolve(strict=True)
    if not raw_path.is_relative_to(directory) or not raw_path.is_file():
        raise ValueError("Wasm must belong to the selected static directory")
    raw = raw_path.read_bytes()
    if not raw.startswith(b"\0asm\x01\0\0\0"):
        raise ValueError("Expected a WebAssembly v1 module")
    packed = gzip.compress(raw, compresslevel=9, mtime=0)
    if gzip.decompress(packed) != raw or len(packed) > max_bytes:
        raise ValueError("Compressed wasm failed roundtrip or exceeds static asset limit")
    for asset in directory.rglob("*"):
        if asset.is_file() and asset != raw_path and asset.stat().st_size > max_bytes:
            raise ValueError(f"Static asset still exceeds {max_bytes} bytes: {asset.relative_to(directory)}")
    compressed_path = raw_path.with_suffix(raw_path.suffix + ".gz")
    if compressed_path.exists():
        raise ValueError("Compressed output already exists; rebuild the clean Trunk export first")
    integrity = "sha384-" + base64.b64encode(hashlib.sha384(packed).digest()).decode("ascii")
    bootstrap = f'''// Sites transport: keep the complete wasm under the per-asset upload limit.
if (typeof DecompressionStream !== "function") {{
  throw new Error("This browser does not support the compressed Cell Editor build. Please use a current WebGPU-capable browser.");
}}
const cellWasmResponse = await fetch({json.dumps(url + '.gz')}, {{ integrity: {json.dumps(integrity)} }});
if (!cellWasmResponse.ok || !cellWasmResponse.body) {{
  throw new Error(`Cell Editor download failed (${{cellWasmResponse.status}})`);
}}
const cellWasmStream = cellWasmResponse.body.pipeThrough(new DecompressionStream("gzip"));
const wasm = await init({{ module_or_path: new Response(cellWasmStream, {{ headers: {{ "Content-Type": "application/wasm" }} }}) }});'''
    html = html[:match.start()] + bootstrap + html[match.end():]
    # Avoid requesting the removed raw asset; fetch above retains SHA-384 integrity.
    preload = r'<link\b[^>]*\bhref=["\']' + re.escape(url) + r'["\'][^>]*>'
    html, removed = re.subn(preload, "", html)
    if removed != 1:
        raise ValueError("Expected exactly one raw wasm preload; source was left unchanged")
    compressed_path.write_bytes(packed)
    temporary = entry.with_suffix(".sites.tmp")
    temporary.write_text(html, encoding="utf-8")
    temporary.replace(entry)
    raw_path.unlink()  # Only this verified generated wasm, now losslessly encoded above.
    return {
        "wasm": relative,
        "raw_bytes": len(raw),
        "compressed_bytes": len(packed),
        "raw_sha256": hashlib.sha256(raw).hexdigest(),
        "compressed_sha256": hashlib.sha256(packed).hexdigest(),
        "transport_integrity": integrity,
    }


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("static_directory", type=Path)
    parser.add_argument("--public-url", default="/", help="Trunk public URL prefix (e.g. /cell/)")
    parser.add_argument("--max-bytes", type=int, default=LIMIT, help="Maximum allowed static asset size in bytes")
    args = parser.parse_args()
    print(json.dumps(prepare(args.static_directory, public_url=args.public_url, max_bytes=args.max_bytes), indent=2))
