"""Exercise Chromium's download manager through an actual loopback TLS stream."""

import importlib
import threading
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
from types import SimpleNamespace

import pytest
from playwright.sync_api import sync_playwright

pytestmark = pytest.mark.integration


def test_browser_manager_saves_original_authenticated_bytes(tmp_path, monkeypatch):
    monkeypatch.syspath_prepend(str(Path(__file__).parents[2] / "tools"))
    module = importlib.import_module("governance_browser_downloads")
    content = b"original retained bytes\0" * 8193
    requests = []

    class Handler(BaseHTTPRequestHandler):
        def log_message(self, *_args):
            pass

        def do_GET(self):
            assert self.headers["Cookie"] == "__Host-openmis=fixture-download-session"
            requests.append(self.path)
            self.send_response(200)
            self.send_header("Content-Type", "application/octet-stream")
            self.send_header("Content-Length", str(len(content)))
            self.end_headers()
            self.wfile.write(content)

    upstream = ThreadingHTTPServer(("127.0.0.1", 0), Handler)
    thread = threading.Thread(target=upstream.serve_forever, daemon=True)
    thread.start()
    fixture = SimpleNamespace(
        root=tmp_path,
        ready={
            "browser_origin": "https://download.example.invalid",
            "endpoint": f"http://127.0.0.1:{upstream.server_port}",
        },
    )
    route = "/api/v1/entity-files/retained/content?version=original"
    try:
        with module.download_transport(fixture) as transport, sync_playwright() as playwright:
            instance = playwright.chromium.launch(args=transport.arguments)
            context = instance.new_context(accept_downloads=True)
            context.add_cookies(
                [
                    {
                        "name": "__Host-openmis",
                        "value": "fixture-download-session",
                        "url": fixture.ready["browser_origin"],
                        "secure": True,
                        "httpOnly": True,
                        "sameSite": "Lax",
                    }
                ]
            )
            page = context.new_page()
            page.route(
                fixture.ready["browser_origin"] + "/",
                lambda intercepted: intercepted.fulfill(
                    content_type="text/html",
                    body=f'<a href="{route}" download="retained.bin">Download</a>',
                ),
            )
            page.goto(fixture.ready["browser_origin"] + "/")
            with page.expect_download() as downloaded:
                page.get_by_role("link", name="Download", exact=True).click()
            output = tmp_path / "downloaded.bin"
            assert downloaded.value.failure() is None, (transport.requests, transport.errors)
            downloaded.value.save_as(output)
            assert output.read_bytes() == content
            assert requests == [route]
            evidence = transport.report()
            assert len(evidence["requests"]) == 1
            assert evidence["requests"][0]["response_bytes"] == len(content)
            context.close()
            instance.close()
    finally:
        upstream.shutdown()
        upstream.server_close()
        thread.join(timeout=5)
