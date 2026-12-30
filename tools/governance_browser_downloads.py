"""Loopback TLS forwarding for browser-managed downloads in isolated UI tests.

Chromium downloads can bypass Playwright route interception. This endpoint keeps
the configured HTTPS origin and forwards real, authenticated response bytes. It
does not manufacture API replies or change the application's download links.
"""

import base64
import hashlib
import ssl
import subprocess
import threading
from contextlib import contextmanager
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from urllib.error import HTTPError
from urllib.parse import urlsplit
from urllib.request import HTTPRedirectHandler, Request

from fixture_transport import opener


class NoRedirect(HTTPRedirectHandler):
    def redirect_request(self, *_args, **_kwargs):
        return None


class DownloadTransport:
    def __init__(self, fixture):
        self.fixture = fixture
        self.requests, self.errors = [], []
        origin = urlsplit(fixture.ready["browser_origin"])
        assert origin.scheme == "https" and origin.hostname and origin.port in (None, 443)
        self.host = origin.hostname
        assert all(c.isalnum() or c in ".-" for c in self.host)
        private = fixture.root / "browser-download-transport"
        private.mkdir(mode=0o700)
        key, certificate = private / "key.pem", private / "certificate.pem"
        subprocess.run(
            [
                "openssl",
                "req",
                "-x509",
                "-newkey",
                "rsa:2048",
                "-nodes",
                "-days",
                "1",
                "-subj",
                "/CN=" + self.host,
                "-addext",
                "subjectAltName=DNS:" + self.host,
                "-keyout",
                str(key),
                "-out",
                str(certificate),
            ],
            check=True,
            capture_output=True,
            timeout=30,
        )
        key.chmod(0o600)
        public = subprocess.run(
            ["openssl", "x509", "-in", str(certificate), "-pubkey", "-noout"],
            check=True,
            capture_output=True,
            timeout=30,
        ).stdout
        der = subprocess.run(
            ["openssl", "pkey", "-pubin", "-outform", "DER"],
            input=public,
            check=True,
            capture_output=True,
            timeout=30,
        ).stdout
        self.certificate_pin = base64.b64encode(hashlib.sha256(der).digest()).decode()
        transport = self

        class Handler(BaseHTTPRequestHandler):
            def log_message(self, *_args):
                pass

            def do_GET(self):
                parsed = urlsplit(self.path)
                if parsed.scheme or parsed.netloc or not parsed.path.startswith("/api/v1/"):
                    self.send_error(404)
                    return
                ready = transport.fixture.ready
                request = Request(
                    ready["endpoint"] + self.path,
                    headers=dict(self.headers),
                    method="GET",
                )
                try:
                    try:
                        response = opener(ready, NoRedirect()).open(request, timeout=120)
                    except HTTPError as error:
                        response = error
                    size, digest = 0, hashlib.sha256()
                    with response:
                        self.send_response(response.status)
                        for name, value in response.headers.items():
                            if name.lower() not in {
                                "connection",
                                "keep-alive",
                                "transfer-encoding",
                                "proxy-authenticate",
                                "proxy-authorization",
                                "te",
                                "trailer",
                                "upgrade",
                            }:
                                self.send_header(name, value)
                        self.send_header("Connection", "close")
                        self.end_headers()
                        while raw := response.read(65_536):
                            self.wfile.write(raw)
                            size += len(raw)
                            digest.update(raw)
                        self.wfile.flush()
                        transport.requests.append(
                            {
                                "method": "GET",
                                "path": self.path,
                                "status": response.status,
                                "response_bytes": size,
                                "sha256": digest.hexdigest(),
                            }
                        )
                except Exception as error:
                    transport.errors.append(type(error).__name__)
                finally:
                    self.close_connection = True

        self.server = ThreadingHTTPServer(("127.0.0.1", 0), Handler)
        tls = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
        tls.load_cert_chain(certificate, key)
        self.server.socket = tls.wrap_socket(self.server.socket, server_side=True)
        self.thread = threading.Thread(target=self.server.serve_forever, daemon=True)

    @property
    def arguments(self):
        return [
            f"--host-resolver-rules=MAP {self.host} 127.0.0.1:{self.server.server_port}",
            "--ignore-certificate-errors-spki-list=" + self.certificate_pin,
            "--proxy-server=direct://",
            "--proxy-bypass-list=*",
        ]

    def report(self):
        assert not self.errors, self.errors
        return {
            "kind": "loopback-tls-original-response-stream",
            "fixture_certificate_only": True,
            "fabricated_api_replies": False,
            "requests": list(self.requests),
            "errors": list(self.errors),
        }


@contextmanager
def download_transport(fixture):
    transport = DownloadTransport(fixture)
    transport.thread.start()
    try:
        yield transport
    finally:
        transport.server.shutdown()
        transport.server.server_close()
        transport.thread.join(timeout=5)
        assert not transport.thread.is_alive()
