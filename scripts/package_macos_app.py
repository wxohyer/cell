#!/usr/bin/env python3
"""Build a local macOS .app with the official Cell icon (no signing/notarization for distribution)."""
import argparse
import json
import plistlib
import shutil
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
APPS = {
    'cell_editor': ('Cell Editor', 'cell_editor_desktop'),
    'cell_blueprint': ('Cell Blueprint', 'cell_blueprint'),
    'cell_app': ('Cell App', 'cell_app'),
    'cell_blueprint_workbench': ('Cell Blueprint Workbench', 'cell_blueprint_workbench'),
    'cell_ui_workbench': ('Cell UI Workbench', 'cell_ui_workbench'),
    'cell_scene_workbench': ('Cell Scene Workbench', 'cell_scene_workbench'),
}


def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument('package', choices=APPS, nargs='?', default='cell_editor')
    p.add_argument('--release', action='store_true')
    p.add_argument('--theme', choices=('dark', 'light'), default='dark')
    p.add_argument('--output', type=Path, help='Parent output directory')
    args = p.parse_args()
    if sys.platform != 'darwin':
        p.error('macOS packaging must run on macOS')
    metadata = json.loads(subprocess.check_output(
        ['cargo', 'metadata', '--locked', '--no-deps', '--format-version', '1'], cwd=ROOT))
    target = Path(metadata['target_directory'])
    name, binary = APPS[args.package]
    bundle = (args.output or target / 'app-bundles') / f'{name}.app'
    if bundle.exists():
        p.error(f'{bundle} already exists; choose a new --output directory')
    command = ['cargo', 'build', '--locked', '-p', args.package, '--bin', binary]
    if args.release:
        command.append('--release')
    subprocess.run(command, cwd=ROOT, check=True)
    macos = bundle / 'Contents/MacOS'
    resources = bundle / 'Contents/Resources'
    macos.mkdir(parents=True)
    resources.mkdir()
    shutil.copy2(target / ('release' if args.release else 'debug') / binary, macos / binary)
    shutil.copy2(ROOT / f'icons/assets/app/generated/cell-icon-app-{args.theme}.icns', resources / 'Cell.icns')
    version = next(item['version'] for item in metadata['packages'] if item['name'] == args.package)
    info = {'CFBundleName': name, 'CFBundleDisplayName': name,
            'CFBundleIdentifier': 'dev.cell.' + args.package.replace('_', '-'),
            'CFBundleExecutable': binary, 'CFBundleIconFile': 'Cell.icns',
            'CFBundlePackageType': 'APPL', 'CFBundleVersion': version,
            'CFBundleShortVersionString': version, 'NSHighResolutionCapable': True}
    (bundle / 'Contents/Info.plist').write_bytes(plistlib.dumps(info))
    subprocess.run(['codesign', '--force', '--sign', '-', str(bundle)], check=True)
    print(bundle)


if __name__ == '__main__':
    main()
