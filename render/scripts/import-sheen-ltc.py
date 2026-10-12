#!/usr/bin/env python3
"""Convert the pinned published LTC volume coefficients without refitting.

Usage: python3 render/scripts/import-sheen-ltc.py /absolute/path/ltc_table_sheen_volume.cpp
Download inputs belong in the task output directory, not the source checkout.
"""
import hashlib
from pathlib import Path
import re
import sys

EXPECTED = "4f441ead09b7003a27c61591f67808fd78acf3adbc8a0c2896045cc167ce37d8"
source = Path(sys.argv[1]).read_bytes()
assert hashlib.sha256(source).hexdigest() == EXPECTED, "source differs from reviewed 2022 volume fit"
values = re.findall(r"Vector3f\(([^)]*)\)", source.decode())
assert len(values) == 1024
header = """// SPDX-License-Identifier: Apache-2.0
// LTC volume-fit data by Tizian Zeltner, Brent Burley, Matt Jen-Yuan Chiang (2022).
// Converted from tizian/ltc-sheen fitting/python/data/ltc_table_sheen_volume.cpp.
// See render/docs/cloth-sheen.md for source hash, license and fitting limitations.
const SHEEN_LTC_TABLE=array<vec3<f32>,1024>(
"""
destination = Path(__file__).resolve().parents[1] / "src/sheen/ltc_table.wgsl"
destination.write_text(header + "".join("    vec3<f32>(" + v.strip() + "),\n" for v in values) + ");\n")
