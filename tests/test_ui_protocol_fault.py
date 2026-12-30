"""The version-negative fixture cannot silently alter ordinary service evidence."""

import json
import sys
import threading
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
from urllib.error import HTTPError
from urllib.request import urlopen

import pytest

sys.path.insert(0, str(Path(__file__).parents[1] / "tools"))
from ui_protocol_fault import unsupported_version  # noqa: E402
from ui_proxy import relay  # noqa: E402


def test_protocol_fault_requires_an_original_successful_supported_capabilities_reply():
    original = b'{"api_version":"1","operations":["get_session"],"read_only":true}'
    for path, status, body in [
        ("/api/v1/auth/session", 200, original),
        ("/api/v1/capabilities", 401, original),
        ("/api/v1/capabilities", 200, b'{"api_version":"2"}'),
        ("/api/v1/capabilities", 200, b" " * (1024 * 1024 + 1)),
    ]:
        with pytest.raises(ValueError):
            unsupported_version(path, status, {}, body, [])
    receipts = []
    headers, delivered = unsupported_version(
        "/api/v1/capabilities",
        200,
        {"content-length": str(len(original)), "ETag": '"original"', "Cache-Control": "no-store"},
        original,
        receipts,
    )
    assert json.loads(delivered) == {**json.loads(original), "api_version": "999"}
    assert headers == {"Content-Length": str(len(delivered)), "Cache-Control": "no-store"}
    assert receipts[0]["positive_service_evidence"] is False
    assert receipts[0]["original_sha256"] != receipts[0]["delivered_sha256"]


def test_native_relay_injects_only_the_declared_successful_capabilities_fault():
    original = b'{"api_version":"1","operations":[]}'

    class Handler(BaseHTTPRequestHandler):
        def log_message(self, *_args):
            pass

        def do_GET(self):
            self.send_response(401 if self.path.endswith("?unauthorized") else 200)
            self.send_header("Content-Type", "application/json")
            self.send_header("Content-Length", str(len(original)))
            self.send_header("ETag", '"original"')
            self.end_headers()
            self.wfile.write(original)

    upstream = ThreadingHTTPServer(("127.0.0.1", 0), Handler)
    thread = threading.Thread(target=upstream.serve_forever, daemon=True)
    thread.start()
    try:
        with relay({"endpoint": "http://127.0.0.1:" + str(upstream.server_port)}) as proxy:
            proxy.protocol_version_fault = True
            for path, status, version in [
                ("/api/v1/capabilities", 200, "999"),
                ("/api/v1/auth/session", 200, "1"),
                ("/api/v1/capabilities?unauthorized", 401, "1"),
            ]:
                try:
                    response = urlopen(proxy.endpoint + path, timeout=5)
                except HTTPError as error:
                    response = error
                with response:
                    body = response.read()
                    assert response.status == status
                    assert json.loads(body)["api_version"] == version
                    assert int(response.headers["Content-Length"]) == len(body)
                    assert response.headers.get("ETag") == (
                        None if version == "999" else '"original"'
                    )
            assert len(proxy.protocol_faults) == 1 and not proxy.errors
    finally:
        upstream.shutdown()
        upstream.server_close()
        thread.join()
