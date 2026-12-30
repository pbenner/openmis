"""Local streaming relay for real fixture responses, including Unix-socket services."""

import hashlib
import io
import json
import threading
from contextlib import contextmanager
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from urllib.error import HTTPError
from urllib.parse import urlsplit
from urllib.request import HTTPRedirectHandler, Request

from fixture_transport import opener
from ui_protocol_fault import unsupported_version

HOP_HEADERS = {
    "connection",
    "keep-alive",
    "proxy-authenticate",
    "proxy-authorization",
    "te",
    "trailer",
    "transfer-encoding",
    "upgrade",
}


class NoRedirect(HTTPRedirectHandler):
    def redirect_request(self, *_args, **_kwargs):
        return None


class Relay:
    def __init__(self, ready):
        self.ready = ready
        self.requests, self.errors = [], []
        self.lock = threading.Lock()
        self.drop_next_write = False
        self.hold_read_prefix = None
        self.held_reads = []
        self.protocol_version_fault = False
        self.protocol_faults = []
        self.response_transform = None
        self.release = threading.Event()
        self.release.set()

    def observe(self, observation):
        with self.lock:
            self.requests.append(observation)

    def release_reads(self):
        self.hold_read_prefix = None
        self.release.set()
        self.held_reads.clear()


@contextmanager
def relay(ready):
    active = Relay(ready)

    class Handler(BaseHTTPRequestHandler):
        protocol_version = "HTTP/1.1"

        def log_message(self, *_args):
            pass

        def forward(self):
            parsed = urlsplit(self.path)
            if (
                parsed.scheme
                or parsed.netloc
                or not self.path.startswith("/")
                or self.path.startswith("//")
            ):
                self.send_error(400)
                return
            try:
                length = int(self.headers.get("Content-Length", "0"))
            except ValueError:
                self.send_error(400)
                return
            if self.headers.get("Transfer-Encoding") or not 0 <= length <= 76 * 1024 * 1024:
                self.send_error(413)
                return
            # Requests are already bounded by the application's public chunk and
            # JSON limits. Replies are relayed incrementally, including large files.
            body = self.rfile.read(length) if length else None
            if body is not None and len(body) != length:
                self.close_connection = True
                return
            request = Request(
                active.ready["endpoint"] + self.path,
                method=self.command,
                data=body,
                headers={
                    k: v
                    for k, v in self.headers.items()
                    if k.lower() not in HOP_HEADERS | {"host", "content-length"}
                },
            )
            try:
                try:
                    response = opener(active.ready, NoRedirect()).open(request, timeout=120)
                except HTTPError as error:
                    response = error
                with response:
                    headers = dict(response.headers)
                    source = response
                    if active.response_transform is not None:
                        transformed = active.response_transform(
                            self.path, response.status, headers, response
                        )
                        if transformed is not None:
                            headers, delivered = transformed
                            source = io.BytesIO(delivered)
                    if (
                        active.protocol_version_fault
                        and self.path == "/api/v1/capabilities"
                        and response.status == 200
                    ):
                        headers, delivered = unsupported_version(
                            self.path,
                            response.status,
                            headers,
                            response.read(1024 * 1024 + 1),
                            active.protocol_faults,
                        )
                        source = io.BytesIO(delivered)
                    drop = False
                    with active.lock:
                        if (
                            self.command in {"POST", "PATCH", "DELETE", "PUT"}
                            and active.drop_next_write
                        ):
                            drop, active.drop_next_write = True, False
                    if (
                        active.hold_read_prefix
                        and self.command == "GET"
                        and self.path.startswith(active.hold_read_prefix)
                    ):
                        active.held_reads.append({"path": self.path, "status": response.status})
                        if not active.release.wait(120):
                            raise TimeoutError("Held fixture read timed out")
                    if not drop:
                        self.send_response(response.status)
                        for key, value in headers.items():
                            if key.lower() not in HOP_HEADERS:
                                self.send_header(key, value)
                        self.send_header("Connection", "close")
                        self.end_headers()
                    size, digest = 0, hashlib.sha256()
                    disconnected = False
                    problem_bytes = bytearray()
                    while chunk := source.read(65_536):
                        size += len(chunk)
                        digest.update(chunk)
                        if response.status >= 400 and len(problem_bytes) <= 1_048_576:
                            problem_bytes.extend(chunk)
                        if not drop:
                            try:
                                self.wfile.write(chunk)
                            except (BrokenPipeError, ConnectionResetError):
                                # Closing an in-progress pinned file response is
                                # the native pause/cancel action. Preserve its
                                # partial observation; never call it completed.
                                if not (
                                    self.command == "GET"
                                    and parsed.path.endswith("/content")
                                    and response.status == 206
                                    and self.headers.get("Range")
                                ):
                                    raise
                                disconnected = True
                                break
                    problem_digest = None
                    if response.status >= 400 and not disconnected and size <= 1_048_576:
                        try:
                            problem_digest = hashlib.sha256(
                                json.dumps(
                                    json.loads(problem_bytes), sort_keys=True, separators=(",", ":")
                                ).encode()
                            ).hexdigest()
                        except (ValueError, UnicodeError):
                            pass
                    active.observe(
                        {
                            "method": self.command,
                            "path": self.path,
                            "status": response.status,
                            "request_bytes": length,
                            "response_bytes": size,
                            "response_sha256": digest.hexdigest(),
                            "problem_digest": problem_digest,
                            "response_headers": {
                                key.lower(): value
                                for key, value in headers.items()
                                if key.lower()
                                in {
                                    "etag",
                                    "content-range",
                                    "content-length",
                                    "content-type",
                                    "accept-ranges",
                                    "retry-after",
                                }
                            },
                            "reply_dropped": drop,
                            "response_complete": not disconnected,
                            "client_disconnected": disconnected,
                            "request_sha256": hashlib.sha256(body or b"").hexdigest(),
                            "idempotency_key": self.headers.get("Idempotency-Key"),
                            "precondition": self.headers.get("If-Match"),
                            "range": self.headers.get("Range"),
                            "if_range": self.headers.get("If-Range"),
                        }
                    )
            except (OSError, ValueError, TimeoutError) as error:
                active.errors.append(type(error).__name__)
            finally:
                self.close_connection = True

        do_GET = do_POST = do_PATCH = do_DELETE = do_PUT = forward

    server = ThreadingHTTPServer(("127.0.0.1", 0), Handler)
    server.daemon_threads = True
    thread = threading.Thread(target=server.serve_forever, daemon=True)
    thread.start()
    active.endpoint = "http://127.0.0.1:" + str(server.server_port)
    try:
        yield active
    finally:
        active.release.set()
        server.shutdown()
        server.server_close()
        thread.join()
