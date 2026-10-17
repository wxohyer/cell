#!/usr/bin/env python3
"""Build a relocatable Linux App/helper directory; no runtime checkout/toolchain."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile

ROOT = Path(__file__).resolve().parents[1]


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--output', type=Path, required=True, help='New deployment directory')
    parser.add_argument('--release', action='store_true')
    parser.add_argument('--offline', action='store_true')
    args = parser.parse_args()
    if not sys.platform.startswith('linux'):
        parser.error('Linux packaging requires Linux')
    os.environ.setdefault('CARGO_TARGET_DIR', '/Volumes/App/codex/cell/build-cache')
    output = args.output.absolute()
    if output.exists() or output.is_symlink():
        parser.error('--output must be a new directory')
    flags = (['--release'] if args.release else []) + (['--offline'] if args.offline else [])
    profile = 'release' if args.release else 'debug'
    metadata = json.loads(subprocess.check_output(['cargo', 'metadata', '--locked', '--no-deps', '--format-version', '1'] + (['--offline'] if args.offline else []), cwd=ROOT))
    target = Path(metadata['target_directory']) / profile
    subprocess.run(['cargo', 'build', '--locked', '-p', 'cell_blueprint_function_wasm', '--no-default-features', '--features', 'native-process-profiles', '--bin', 'cell-function-runner'] + flags, cwd=ROOT, check=True)
    helper = target / 'cell-function-runner'
    with helper.open('rb') as source:
        digest = hashlib.file_digest(source, 'sha256').hexdigest()
    subprocess.run(['cargo', 'build', '--locked', '-p', 'cell_editor', '--bin', 'cell_editor_desktop'] + flags, cwd=ROOT, check=True, env={**os.environ, 'CELL_FUNCTION_HELPER_SHA256': digest})
    output.parent.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(prefix='.cell-linux-stage-', dir=output.parent) as temporary:
        stage = Path(temporary) / 'Cell'
        (stage / 'bin').mkdir(parents=True)
        (stage / 'libexec').mkdir()
        shutil.copy2(target / 'cell_editor_desktop', stage / 'bin/cell_editor_desktop')
        shutil.copy2(helper, stage / 'libexec/cell-function-runner')
        with (stage / 'libexec/cell-function-runner').open('rb') as source:
            if hashlib.file_digest(source, 'sha256').hexdigest() != digest:
                raise ValueError('helper changed while packaging')
        (stage / 'cell-function-helper.json').write_text(json.dumps({'policy': 1, 'relative_path': '../libexec/cell-function-runner', 'sha256': digest}, indent=2) + '\n')
        stage.rename(output)
    print(output)


if __name__ == '__main__':
    main()
