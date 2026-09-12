#!/usr/bin/env python3
"""Fetch pinned, verified local research inputs without clobbering existing files."""

import argparse
import hashlib
import http.client
import json
import math
import os
from pathlib import Path
import re
import sys
import tempfile
import time
import urllib.error
import urllib.parse
import urllib.request


PROJECT_DIR = Path(__file__).resolve().parents[1]
MANIFEST_PATH = PROJECT_DIR / "assets" / "sources.json"
OUTPUT_DIR = PROJECT_DIR / "assets" / "downloaded"
REVISION = "3b392c0e54fc4c30290697fde6268caa7964d4e8"
URL_PREFIX = (
    "https://huggingface.co/datasets/ZehaoYu/mip-splatting/resolve/"
    + REVISION
    + "/"
)
MAX_TOTAL_BYTES = 100_000_000
CHUNK_BYTES = 1024 * 1024


class DownloadError(Exception):
    """A bounded download could not be safely completed."""


class HttpsRedirectHandler(urllib.request.HTTPRedirectHandler):
    def redirect_request(self, req, fp, code, msg, headers, newurl):
        if urllib.parse.urlsplit(newurl).scheme != "https":
            raise DownloadError("Refusing a redirect that leaves HTTPS")
        return super().redirect_request(req, fp, code, msg, headers, newurl)


def load_manifest():
    with MANIFEST_PATH.open(encoding="utf-8") as source:
        manifest = json.load(source)
    if manifest.get("schema_version") != 1 or manifest.get("revision") != REVISION:
        raise DownloadError("Unsupported manifest schema or unpinned model revision")
    models = manifest.get("models", {})
    if not models:
        raise DownloadError("Manifest contains no models")
    for name, model in models.items():
        filename = model.get("filename", "")
        size = model.get("size_bytes")
        if (
            not re.fullmatch(r"[a-z][a-z0-9_-]*", name)
            or not re.fullmatch(r"[a-z][a-z0-9_-]*\.ksplat", filename)
            or model.get("url") != URL_PREFIX + filename
            or type(size) is not int
            or not 0 < size <= MAX_TOTAL_BYTES
            or not re.fullmatch(r"[0-9a-f]{64}", model.get("sha256", ""))
        ):
            raise DownloadError(f"Invalid manifest entry: {name}")
    if any(name not in models for name in manifest.get("default_models", [])):
        raise DownloadError("Unknown default model in manifest")
    return manifest


def matches(path, model):
    if path.is_symlink():
        raise DownloadError(f"Refusing symbolic-link destination: {path}")
    if not path.exists():
        return False
    if not path.is_file():
        raise DownloadError(f"Destination is not a regular file: {path}")
    if path.stat().st_size != model["size_bytes"]:
        return False
    digest = hashlib.sha256()
    with path.open("rb") as source:
        for chunk in iter(lambda: source.read(CHUNK_BYTES), b""):
            digest.update(chunk)
    return digest.hexdigest() == model["sha256"]


def fetch_model(name, model, output_dir, force=False, timeout=180.0):
    destination = output_dir / model["filename"]
    if matches(destination, model):
        print(f"skip {name}: verified {model['size_bytes']:,} bytes")
        return 0
    if destination.exists() and not force:
        raise DownloadError(
            f"Existing file does not match the manifest: {destination}. "
            "Preserved it; use --force only if you intend to replace it."
        )

    # Keep temporary data on the destination filesystem for atomic publication.
    handle, temporary_name = tempfile.mkstemp(
        prefix=f".{model['filename']}.", suffix=".part", dir=output_dir
    )
    temporary = Path(temporary_name)
    deadline = time.monotonic() + timeout
    total = 0
    digest = hashlib.sha256()
    try:
        with os.fdopen(handle, "wb") as target:
            request = urllib.request.Request(
                model["url"],
                headers={
                    "User-Agent": "Cell-Gaussian-Splatting-Research/1.0",
                    "Accept-Encoding": "identity",
                },
            )
            opener = urllib.request.build_opener(HttpsRedirectHandler())
            print(f"fetch {name}: {model['size_bytes']:,} bytes", flush=True)
            with opener.open(request, timeout=min(30.0, timeout)) as response:
                if response.status != 200:
                    raise DownloadError(f"Unexpected HTTP status: {response.status}")
                length = response.headers.get("Content-Length")
                if length is not None and int(length) != model["size_bytes"]:
                    raise DownloadError(f"Unexpected Content-Length for {name}: {length}")
                while True:
                    if time.monotonic() >= deadline:
                        raise DownloadError(f"Download time budget exceeded for {name}")
                    chunk = response.read(min(CHUNK_BYTES, model["size_bytes"] - total + 1))
                    if not chunk:
                        break
                    total += len(chunk)
                    if total > model["size_bytes"] or total > MAX_TOTAL_BYTES:
                        raise DownloadError(f"Download byte budget exceeded for {name}")
                    digest.update(chunk)
                    target.write(chunk)
                if time.monotonic() >= deadline:
                    raise DownloadError(f"Download time budget exceeded for {name}")
            if total != model["size_bytes"] or digest.hexdigest() != model["sha256"]:
                raise DownloadError(f"Size or SHA256 verification failed for {name}")
            target.flush()
            os.fsync(target.fileno())

        # Recheck after network I/O. An existing valid copy needs no replacement.
        if matches(destination, model):
            print(f"skip {name}: another verified copy is already present")
            return total
        if force:
            os.replace(temporary, destination)
        else:
            # Atomic no-clobber publication: even a concurrently created user file
            # is preserved. A normal check followed by os.replace would have a race.
            try:
                os.link(temporary, destination)
            except FileExistsError as error:
                raise DownloadError(
                    f"Destination appeared during download; preserved it: {destination}"
                ) from error
        print(f"ready {name}: {destination}")
        return total
    finally:
        temporary.unlink(missing_ok=True)


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "models", nargs="*", metavar="MODEL",
        help="materials, ficus, chair, bonsai, or all; default: materials ficus",
    )
    parser.add_argument(
        "--force", action="store_true",
        help="explicitly replace an existing regular file that fails verification",
    )
    parser.add_argument(
        "--timeout", type=float, default=180.0, metavar="SECONDS",
        help="per-model time budget checked between reads (default: 180; socket wait <=30)",
    )
    args = parser.parse_args(argv)
    try:
        if not math.isfinite(args.timeout) or not 0 < args.timeout <= 900:
            raise DownloadError("--timeout must be between 0 and 900 seconds")
        manifest = load_manifest()
        models = manifest["models"]
        names = args.models or manifest["default_models"]
        if "all" in names:
            if names != ["all"]:
                raise DownloadError("Use all by itself, or list individual model names")
            names = list(models)
        names = list(dict.fromkeys(names))
        if not names or any(name not in models for name in names):
            raise DownloadError("Unknown model; choose " + ", ".join(models) + ", or all")
        if sum(models[name]["size_bytes"] for name in names) > MAX_TOTAL_BYTES:
            raise DownloadError("Selected models exceed the 100 MB invocation budget")
        if OUTPUT_DIR.is_symlink():
            raise DownloadError(f"Refusing symbolic-link download directory: {OUTPUT_DIR}")
        OUTPUT_DIR.mkdir(parents=True, exist_ok=True)
        print("Local research inputs only; model redistribution permission is unconfirmed.")
        failures = 0
        for name in names:
            try:
                fetch_model(name, models[name], OUTPUT_DIR, args.force, args.timeout)
            except (
                DownloadError, OSError, urllib.error.URLError,
                http.client.HTTPException, ValueError,
            ) as error:
                print(f"error {name}: {error}", file=sys.stderr)
                failures += 1
        return 1 if failures else 0
    except (DownloadError, OSError, ValueError, KeyError) as error:
        print(f"error: {error}", file=sys.stderr)
        return 1


if __name__ == "__main__":
    raise SystemExit(main())
