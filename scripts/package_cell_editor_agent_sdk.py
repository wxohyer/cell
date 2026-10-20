#!/usr/bin/env python3
"""Package the Python companion without changing the C7 managed CLI layout."""
import argparse
import hashlib
import io
import json
import os
from pathlib import Path
import tarfile
import tempfile

ROOT = Path(__file__).resolve().parents[1]
SOURCE = ROOT / 'app/cell_editor_cli/python'
FILES = ('cell_editor_agent.py', 'README.md', 'recipes/read_project.py',
         'recipes/edit_property.py', 'recipes/check_run.py')


def package(output, source=SOURCE):
    output = Path(output)
    if not output.is_absolute() or not output.parent.is_dir():
        raise ValueError('output must be an absolute path with an existing parent')
    contents = []
    for name in FILES:
        path = source / name
        if path.is_symlink() or not path.is_file():
            raise ValueError(f'missing regular SDK source: {name}')
        if path.stat().st_size > 1024 * 1024:
            raise ValueError(f'SDK source exceeds 1 MiB: {name}')
        body = path.read_bytes()
        if len(body) > 1024 * 1024:
            raise ValueError(f'SDK source exceeds 1 MiB: {name}')
        contents.append((name, body))
    # Build a deterministic, fixed-member archive, then publish with no clobber.
    memory = io.BytesIO()
    with tarfile.open(fileobj=memory, mode='w', format=tarfile.USTAR_FORMAT) as archive:
        for name, body in contents:
            info = tarfile.TarInfo('cell_editor_agent_sdk/' + name)
            info.size = len(body)
            info.mode = 0o644
            info.mtime = 0
            archive.addfile(info, io.BytesIO(body))
    import gzip
    body = gzip.compress(memory.getvalue(), mtime=0)
    handle, temporary = tempfile.mkstemp(prefix='.cell-agent-sdk-', dir=output.parent)
    try:
        with os.fdopen(handle, 'wb') as stream:
            stream.write(body)
            stream.flush()
            os.fsync(stream.fileno())
        os.link(temporary, output)  # Fails atomically if any output already exists.
    finally:
        os.unlink(temporary)
    return {'archive': str(output), 'sha256': hashlib.sha256(body).hexdigest(),
            'bytes': len(body), 'files': [name for name, _ in contents],
            'cli': 'separate existing C7 managed installation; explicit executable path required'}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--output', required=True)
    args = parser.parse_args()
    try:
        print(json.dumps(package(args.output), ensure_ascii=False))
    except (OSError, ValueError) as error:
        parser.exit(1, str(error) + '\n')


if __name__ == '__main__':
    main()
