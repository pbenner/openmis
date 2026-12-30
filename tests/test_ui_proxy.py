"""The graphical relay preserves actual bytes/status and omits credentials from evidence."""

import json
import socket
import struct
import sys
import threading
import time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
from urllib.parse import urlsplit
from urllib.request import Request, urlopen

sys.path.insert(0, str(Path(__file__).parents[1] / "tools"))
from ui_proxy import relay  # noqa: E402


def test_streaming_relay_preserves_real_responses_without_recording_secrets():
    content = b"original bytes\x00\xff" * 10_000

    class Handler(BaseHTTPRequestHandler):
        def log_message(self, *_args):
            pass

        def do_GET(self):
            assert self.headers["Authorization"] == "Bearer private-fixture-token"
            self.send_response(206)
            self.send_header("Content-Type", "application/octet-stream")
            self.send_header("Content-Length", str(len(content)))
            self.send_header("ETag", '"exact-version"')
            self.end_headers()
            self.wfile.write(content)

    upstream = ThreadingHTTPServer(("127.0.0.1", 0), Handler)
    thread = threading.Thread(target=upstream.serve_forever, daemon=True)
    thread.start()
    try:
        with relay({"endpoint": "http://127.0.0.1:" + str(upstream.server_port)}) as proxy:
            request = Request(
                proxy.endpoint + "/api/v1/files/content",
                headers={
                    "Authorization": "Bearer private-fixture-token",
                    "Range": "bytes=0-159999",
                },
            )
            with urlopen(request, timeout=5) as response:
                assert response.status == 206 and response.headers["ETag"] == '"exact-version"'
                assert response.read() == content
            deadline = time.monotonic() + 5
            while not proxy.requests:
                assert time.monotonic() < deadline
                time.sleep(0.01)
            assert proxy.requests[0]["response_bytes"] == len(content)
            assert not proxy.errors
            assert "private-fixture-token" not in json.dumps(proxy.requests)
    finally:
        upstream.shutdown()
        upstream.server_close()
        thread.join()


def test_pausing_a_real_file_stream_retains_an_explicitly_incomplete_request():
    size = 64 * 1024**2

    class Handler(BaseHTTPRequestHandler):
        def log_message(self, *_args):
            pass

        def do_GET(self):
            self.send_response(206)
            self.send_header("Content-Type", "application/octet-stream")
            self.send_header("Content-Length", str(size))
            self.end_headers()
            try:
                for _ in range(size // 65_536):
                    self.wfile.write(b"a" * 65_536)
            except (BrokenPipeError, ConnectionResetError):
                pass

    upstream = ThreadingHTTPServer(("127.0.0.1", 0), Handler)
    thread = threading.Thread(target=upstream.serve_forever, daemon=True)
    thread.start()
    try:
        with relay({"endpoint": "http://127.0.0.1:" + str(upstream.server_port)}) as proxy:
            endpoint = urlsplit(proxy.endpoint)
            with socket.create_connection((endpoint.hostname, endpoint.port), timeout=5) as client:
                client.sendall(
                    f"GET /api/v1/entity-files/file/content?version=one HTTP/1.1\r\nHost: fixture\r\nRange: bytes=0-{size - 1}\r\n\r\n".encode()
                )
                headers = b""
                while b"\r\n\r\n" not in headers:
                    headers += client.recv(4096)
                client.setsockopt(socket.SOL_SOCKET, socket.SO_LINGER, struct.pack("ii", 1, 0))
            deadline = time.monotonic() + 5
            while not proxy.requests:
                assert time.monotonic() < deadline
                time.sleep(0.01)
            observed = proxy.requests[0]
            assert observed["client_disconnected"] is True
            assert observed["response_complete"] is False
            assert 0 < observed["response_bytes"] < size
            assert observed["range"] == f"bytes=0-{size - 1}"
            assert not proxy.errors
    finally:
        upstream.shutdown()
        upstream.server_close()
        thread.join()
