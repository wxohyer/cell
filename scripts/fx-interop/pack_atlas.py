#!/usr/bin/env python3
"""Pack real engine RGBA PNG frames; never synthesizes effect pixels."""
import argparse
import hashlib
import json
import struct
import zlib
from pathlib import Path


def read_png(path):
    data = path.read_bytes()
    if data[:8] != b"\x89PNG\r\n\x1a\n":
        raise ValueError(f"not PNG: {path}")
    pos, compressed = 8, bytearray()
    while pos < len(data):
        size = struct.unpack_from(">I", data, pos)[0]
        kind, payload = data[pos + 4:pos + 8], data[pos + 8:pos + 8 + size]
        if kind == b"IHDR":
            w, h, depth, color, compression, filtering, interlace = struct.unpack(">IIBBBBB", payload)
            if (depth, color, compression, filtering, interlace) != (8, 6, 0, 0, 0):
                raise ValueError(f"expected noninterlaced RGBA8 PNG: {path}")
        if kind == b"IDAT":
            compressed.extend(payload)
        pos += size + 12
    raw, rows, prior = zlib.decompress(compressed), [], bytearray(w * 4)
    stride = w * 4
    for y in range(h):
        base = y * (stride + 1)
        method, row = raw[base], bytearray(raw[base + 1:base + 1 + stride])
        for x in range(stride):
            a, b, c = (row[x - 4] if x >= 4 else 0), prior[x], (prior[x - 4] if x >= 4 else 0)
            if method == 1:
                pred = a
            elif method == 2:
                pred = b
            elif method == 3:
                pred = (a + b) // 2
            elif method == 4:
                p = a + b - c
                ds = [abs(p - a), abs(p - b), abs(p - c)]
                pred = [a, b, c][ds.index(min(ds))]
            elif method == 0:
                pred = 0
            else:
                raise ValueError("unknown PNG filter")
            row[x] = (row[x] + pred) & 255
        rows.append(row)
        prior = row
    return w, h, rows


def write_png(path, w, h, rows):
    def chunk(kind, data):
        return struct.pack(">I", len(data)) + kind + data + struct.pack(">I", zlib.crc32(kind + data))
    raw = b"".join(b"\0" + row for row in rows)
    path.write_bytes(b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", w, h, 8, 6, 0, 0, 0))
                     + chunk(b"sRGB", b"\0") + chunk(b"IDAT", zlib.compress(raw, 9)) + chunk(b"IEND", b""))


def pack(directory):
    source = json.loads((directory / "provenance.json").read_text())
    frames = [directory / "frames" / f"frame_{i:03d}.png" for i in range(16)]
    atlas = [bytearray(512 * 4) for _ in range(512)]
    checks = []
    for i, path in enumerate(frames):
        w, h, rows = read_png(path)
        if (w, h) != (124, 124):
            raise ValueError(f"expected 124x124: {path}")
        alpha = [row[x] for row in rows for x in range(3, len(row), 4)]
        visible = sum(a > 0 for a in alpha)
        fractional = sum(0 < a < 255 for a in alpha)
        if not visible or min(alpha) != 0 or not fractional:
            raise ValueError(f"frame lacks transparent background and translucent effect: {path}")
        checks.append({"file": str(path), "sha256": hashlib.sha256(path.read_bytes()).hexdigest(),
                       "alpha_min": min(alpha), "alpha_max": max(alpha),
                       "nonzero_alpha_pixels": visible, "fractional_alpha_pixels": fractional})
        ox, oy = (i % 4) * 128, (i // 4) * 128
        for ty in range(128):
            sy = max(0, min(123, ty - 2))
            for tx in range(128):
                sx = max(0, min(123, tx - 2))
                atlas[oy + ty][(ox + tx) * 4:(ox + tx + 1) * 4] = rows[sy][sx * 4:sx * 4 + 4]
    if len({v["sha256"] for v in checks}) < 12:
        raise ValueError("sequence does not contain enough distinct rendered frames")
    image = directory / "atlas.png"
    write_png(image, 512, 512, atlas)
    # Opaque diagnostic composites make the actual alpha visible in viewers that
    # display straight RGB directly. They are not the imported source texture.
    linear = [(v / 255 / 12.92 if v / 255 <= .04045 else ((v / 255 + .055) / 1.055) ** 2.4)
              for v in range(256)]
    previews = {}
    for background, label in [(0.0, "black"), (1.0, "white")]:
        composite = []
        for row in atlas:
            result_row = bytearray()
            for x in range(0, len(row), 4):
                alpha = row[x + 3] / 255
                for c in row[x:x + 3]:
                    v = linear[c] * alpha + background * (1 - alpha)
                    result_row.append(round(255 * (v * 12.92 if v <= .0031308 else 1.055 * v ** (1 / 2.4) - .055)))
                result_row.append(255)
            composite.append(result_row)
        preview = directory / f"preview-{label}.png"
        write_png(preview, 512, 512, composite)
        previews[label] = str(preview)
    result = {"status": "rendered_and_pixel_checked", **source,
              "atlas": str(image), "width": 512, "height": 512, "columns": 4, "rows": 4,
              "first_frame": 0, "frame_count": 16, "padding_pixels": 2,
              "order": "row_major_top_left", "alpha": "straight", "color_space": "srgb",
              "fps": source.get("capture_fps", 16), "loop": False, "sha256": hashlib.sha256(image.read_bytes()).hexdigest(),
              "processing": "Packing and 2px edge extension only; all content pixels rendered by source engine.",
              "diagnostic_previews": previews,
              "frames": checks}
    (directory / "manifest.json").write_text(json.dumps(result, ensure_ascii=False, indent=2) + "\n")
    print(json.dumps({k: result[k] for k in ["source_tool", "source_version", "atlas", "sha256", "status"]}))


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("directory", type=Path)
    pack(parser.parse_args().directory)
