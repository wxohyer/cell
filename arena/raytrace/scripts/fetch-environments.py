#!/usr/bin/env python3
"""Fetch the pinned CC0 preview environment into the ignored Native Host cache."""
import hashlib
import json
import os
from pathlib import Path
import tempfile
from urllib.parse import urlparse
from urllib.request import Request, urlopen

root = Path(__file__).resolve().parents[1]
manifest = json.loads((root / "assets/environment-manifest.json").read_text())
cache = root / "target/environments/polyhaven"
cache.mkdir(parents=True, exist_ok=True)
for record in manifest["files"]:
    filename = record["file"]
    if not filename or Path(filename).name != filename or filename in (".", ".."):
        raise ValueError("invalid manifest filename")
    source = urlparse(record["url"])
    if source.scheme != "https" or source.netloc != "dl.polyhaven.org":
        raise ValueError("manifest source must be the official HTTPS download host")
    output = cache / filename
    if output.exists():
        if output.stat().st_size != record["bytes"] or hashlib.sha256(output.read_bytes()).hexdigest() != record["sha256"]:
            raise ValueError(f"existing cache has unexpected bytes: {output}")
        print(f"verified cache: {filename}")
        continue
    count = 0
    digest = hashlib.sha256()
    temporary = None
    try:
        with tempfile.NamedTemporaryFile(dir=cache, prefix="cell-environment-", delete=False) as file:
            temporary = Path(file.name)
            with urlopen(Request(record["url"], headers={"User-Agent": "CellRaytracePreview/1.0"}), timeout=60) as response:
                if urlparse(response.url).netloc != "dl.polyhaven.org":
                    raise ValueError("download redirected outside the official asset host")
                while chunk := response.read(65536):
                    count += len(chunk)
                    if count > min(record["bytes"], 64 * 1024 * 1024):
                        raise ValueError("environment download exceeds its byte budget")
                    digest.update(chunk)
                    file.write(chunk)
        if count != record["bytes"] or digest.hexdigest() != record["sha256"]:
            raise ValueError("environment content digest mismatch")
        # Atomic, exclusive publication; an existing cache is never overwritten.
        os.link(temporary, output)
        print(f"downloaded: {filename} ({count} bytes)")
    finally:
        if temporary is not None:
            temporary.unlink(missing_ok=True)
