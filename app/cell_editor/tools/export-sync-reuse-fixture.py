#!/usr/bin/env python3
"""Export a bounded, byte-identical saved Native App fixture for the E5 browser test."""
import argparse
import hashlib
import json
from pathlib import Path
import shutil
from urllib.parse import quote


def export(source, destination):
    if source.is_symlink() or destination.exists():
        raise ValueError("source must be real and destination new")
    report_path = source / "app-native.json"
    if report_path.stat().st_size > 4 * 1024 * 1024:
        raise ValueError("Native report budget")
    report = json.loads(report_path.read_text())
    if report.get("passed") is not True or report.get("cost_plan") != "M6E5b-app-pair-v1":
        raise ValueError("successful new Native E5 App report required")
    project = source / "ReuseQA.cell"
    if project.is_symlink() or not project.is_dir():
        raise ValueError("saved fixture must be a real directory")
    pending, files, total = [project], [], 0
    while pending:
        directory = pending.pop()
        for path in sorted(directory.iterdir()):
            if path.is_symlink():
                raise ValueError("fixture rejects symlinks")
            if path.is_dir():
                pending.append(path)
            elif path.is_file():
                relative = path.relative_to(project).as_posix()
                if relative == ".cell/session.lock" or relative.startswith(".cell/session-heartbeats/"):
                    raise ValueError("export requires formal close and no active writer lease")
                total += path.stat().st_size
                files.append((relative, path))
            else:
                raise ValueError("fixture rejects special files")
            if len(files) + len(pending) > 512 or total > 32 * 1024 * 1024:
                raise ValueError("fixture count/byte budget")
    if (source / "identity.cellfn").stat().st_size > 16 * 1024 * 1024 + 256 * 1024:
        raise ValueError("archive byte budget")
    archive = (source / "identity.cellfn").read_bytes()
    if "sha256:" + hashlib.sha256(archive).hexdigest() != report["identity"]["archive_sha256"]:
        raise ValueError("Native archive differs from report")
    destination.mkdir()
    manifest_files = []
    for relative, path in sorted(files):
        content = path.read_bytes()
        target = destination / "project" / relative
        target.parent.mkdir(parents=True, exist_ok=True)
        target.write_bytes(content)
        manifest_files.append({"path": relative, "sha256": hashlib.sha256(content).hexdigest(), "bytes": len(content), "url": "project/" + quote(relative, safe="/")})
    shutil.copyfile(source / "identity.cellfn", destination / "identity.cellfn")
    manifest = {"schema_id": "cell.app_sync_reuse_fixture", "schema_version": 1,
                "native_report_sha256": hashlib.sha256(report_path.read_bytes()).hexdigest(),
                "identity": report["identity"], "source": report["source"],
                "root_asset": report["root_asset"], "input_variable": report["input_variable"],
                "files": manifest_files}
    (destination / "fixture.json").write_text(json.dumps(manifest, indent=2) + "\n")
    return manifest


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("native_export", type=Path)
    parser.add_argument("new_http_directory", type=Path)
    args = parser.parse_args()
    export(args.native_export, args.new_http_directory)


if __name__ == "__main__":
    main()
