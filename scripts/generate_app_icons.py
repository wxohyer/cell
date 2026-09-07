#!/usr/bin/env python3
"""Regenerate platform branding from the six reviewed SVG sources, without editing them."""
import argparse
import hashlib
import json
import shutil
import struct
import subprocess
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
BASE = ROOT / 'icons/assets/app'
OUT = BASE / 'generated'


def platform_assets():
    for theme in ('dark', 'light'):
        images = [(size, (OUT / f'cell-icon-app-{theme}-{size}.png').read_bytes())
                  for size in (16, 32, 64, 128, 256)]
        offset = 6 + 16 * len(images)
        entries = []
        for size, data in images:
            entries.append(struct.pack('<BBBBHHII', size % 256, size % 256, 0, 0,
                                       1, 32, len(data), offset))
            offset += len(data)
        (OUT / f'cell-icon-app-{theme}.ico').write_bytes(
            struct.pack('<HHH', 0, 1, len(images)) + b''.join(entries)
            + b''.join(data for _, data in images))
        chunks = []
        for tag, size in [('icp4', 16), ('icp5', 32), ('icp6', 64),
                          ('ic07', 128), ('ic08', 256), ('ic09', 512), ('ic10', 1024),
                          ('ic11', 32), ('ic12', 64), ('ic13', 256), ('ic14', 512)]:
            data = (OUT / f'cell-icon-app-{theme}-{size}.png').read_bytes()
            chunks.append(tag.encode() + struct.pack('>I', len(data) + 8) + data)
        body = b''.join(chunks)
        (OUT / f'cell-icon-app-{theme}.icns').write_bytes(b'icns' + struct.pack('>I', len(body) + 8) + body)

    web = BASE / 'web'
    web.mkdir(exist_ok=True)
    for source, destination in [('cell-icon-small-32.png', 'favicon.png'),
                                ('cell-icon-app-dark-180.png', 'apple-touch-icon.png')]:
        shutil.copyfile(OUT / source, web / destination)
    svg = (BASE / 'source/cell-icon-small.svg').read_text()
    (web / 'favicon.svg').write_text(svg.replace('currentColor', '#2F6DF2'))


def hashes():
    return {str(p.relative_to(BASE)): hashlib.sha256(p.read_bytes()).hexdigest()
            for folder in ('source', 'generated', 'web') for p in sorted((BASE / folder).iterdir())
            if p.is_file()}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--check', action='store_true', help='Verify archived source/output hashes')
    args = parser.parse_args()
    manifest = BASE / 'checksums.json'
    if args.check:
        if json.loads(manifest.read_text()) != hashes():
            raise SystemExit('Application icon assets changed; regenerate and review them.')
        print('Application icon source/output hashes match.')
    else:
        subprocess.run(['cargo', 'run', '--locked', '-p', 'cell_icons', '--example',
                        'generate_app_icons'], cwd=ROOT, check=True)
        platform_assets()
        manifest.write_text(json.dumps(hashes(), indent=2) + '\n')


if __name__ == '__main__':
    main()
