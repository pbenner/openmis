"""Native driver transport rejects remote control and sanitizes remote failures."""

import json
import sys
import threading
from contextlib import contextmanager
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path

import pytest

sys.path.insert(0, str(Path(__file__).parents[1] / "tools"))
from ui_webdriver import DriverError, WebDriver  # noqa: E402


@contextmanager
def endpoint(response, status=200):
    requests = []

    class Handler(BaseHTTPRequestHandler):
        def log_message(self, *_args):
            pass

        def do_GET(self):
            requests.append(self.path)
            self.send_response(status)
            self.send_header("Content-Type", "application/json")
            self.end_headers()
            self.wfile.write(json.dumps(response).encode())

    server = ThreadingHTTPServer(("127.0.0.1", 0), Handler)
    thread = threading.Thread(target=server.serve_forever, daemon=True)
    thread.start()
    try:
        yield "http://127.0.0.1:" + str(server.server_port), requests
    finally:
        server.shutdown()
        server.server_close()
        thread.join()


def test_native_driver_requires_a_literal_local_endpoint():
    for bad in [
        "https://127.0.0.1:4444",
        "http://example.org:4444",
        "http://localhost:4444",
        "http://user:secret@127.0.0.1:4444",
        "http://127.0.0.1:4444/?secret=x",
        "http://127.0.0.1:4444/subpath",
        "http://127.0.0.1",
    ]:
        with pytest.raises(ValueError, match="loopback"):
            WebDriver(bad)
    WebDriver("http://[::1]:4444/")


def test_native_driver_observes_real_replies_and_redacts_remote_error_details():
    with endpoint({"value": {"ready": True}}) as (uri, requests):
        assert WebDriver(uri).request("GET", "/status") == {"ready": True}
        assert requests == ["/status"]
    with endpoint(
        {"value": {"error": "invalid argument", "message": "secret-form-value"}}, 400
    ) as (uri, _):
        with pytest.raises(DriverError) as error:
            WebDriver(uri).request("GET", "/status")
        assert str(error.value) == "WebDriver: invalid argument"


@pytest.mark.parametrize("code", ["unknown error", "script timeout", "no such window"])
def test_native_driver_preserves_runtime_failure_codes_without_remote_values(code):
    with endpoint(
        {"value": {"error": code, "message": "secret-form-value", "data": "secret-token"}},
        500,
    ) as (uri, _):
        with pytest.raises(DriverError) as error:
            WebDriver(uri).request("GET", "/status")
        assert str(error.value) == "WebDriver: " + code


@pytest.mark.parametrize("code", ["secret-form-value", ["secret-token"], {"secret": "value"}])
def test_native_driver_redacts_unknown_and_malformed_error_codes(code):
    with endpoint({"value": {"error": code, "message": "secret-form-value"}}, 500) as (uri, _):
        with pytest.raises(DriverError) as error:
            WebDriver(uri).request("GET", "/status")
        assert str(error.value) == "WebDriver: driver request failed"
