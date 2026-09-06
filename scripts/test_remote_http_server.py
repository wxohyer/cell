#!/usr/bin/env python3
"""Loopback-only deterministic streaming fixture for browser transport tests."""
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import time


class Handler(BaseHTTPRequestHandler):
    def do_GET(self):
        body = b'{"schema_version":1,"projects":[]}'
        if self.path.startswith('/large/'):
            body = b' ' * 1024 + body
        self.send_response(200)
        self.send_header('Access-Control-Allow-Origin', '*')
        self.send_header('Content-Type', 'application/json')
        self.send_header('Content-Length', str(len(body)))
        self.end_headers()
        self.wfile.flush()
        if self.path.startswith('/slow/'):
            time.sleep(0.8)
        try:
            self.wfile.write(body)
        except (BrokenPipeError, ConnectionResetError):
            pass

    def log_message(self, *args):
        pass


if __name__ == '__main__':
    ThreadingHTTPServer(('127.0.0.1', 18093), Handler).serve_forever()
