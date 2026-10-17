#!/usr/bin/env python3
"""Serve the sibling web-dist from loopback with Web isolation headers."""
import argparse
from functools import partial
from http.server import SimpleHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path

class OfflineHandler(SimpleHTTPRequestHandler):
    extensions_map = {**SimpleHTTPRequestHandler.extensions_map,
                      '.wasm': 'application/wasm', '.js': 'text/javascript',
                      '.mjs': 'text/javascript', '.svg': 'image/svg+xml'}

    def end_headers(self):
        self.send_header('Cross-Origin-Opener-Policy', 'same-origin')
        self.send_header('Cross-Origin-Embedder-Policy', 'require-corp')
        self.send_header('Cross-Origin-Resource-Policy', 'same-origin')
        self.send_header('Cache-Control', 'no-store')
        self.send_header('X-Content-Type-Options', 'nosniff')
        super().end_headers()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--port', type=int, default=18125,
                        help='loopback HTTP port (default: 18125; 0 selects a free port)')
    args = parser.parse_args()
    if not 0 <= args.port <= 65535:
        parser.error('--port must be from 0 through 65535')
    root = Path(__file__).resolve().parent / 'web-dist'
    for path in ['index.html', 'cell-function-wasm/runner.js', 'cell-function-wasm/worker.js']:
        if not (root / path).is_file():
            parser.error(f'missing sibling web-dist file: {path}')
    if len(list(root.glob('cell_editor-*_bg.wasm'))) != 1:
        parser.error('expected exactly one built Cell Editor WASM in sibling web-dist')
    handler = partial(OfflineHandler, directory=str(root))
    try:
        server = ThreadingHTTPServer(('127.0.0.1', args.port), handler)
    except OSError as error:
        parser.exit(1, f'Cannot bind loopback port {args.port}: {error}\nChoose another --port.\n')
    print(f'Cell static root: {root}', flush=True)
    print(f'Open http://127.0.0.1:{server.server_port}/', flush=True)
    print('Keep this process running. External Internet is unnecessary for the bundled runtime; loopback HTTP must remain available.', flush=True)
    try:
        server.serve_forever()
    except KeyboardInterrupt:
        pass
    finally:
        server.server_close()

if __name__ == '__main__':
    main()
