"""Drop an actual accepted HTTP response at a controlled transport boundary."""

import json
from http.client import RemoteDisconnected
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from threading import Thread
from urllib.error import URLError
from urllib.request import Request

from files_http import FileClient


def lose_response(client, path, body, revision, key):
    observed = {}

    class Drop(BaseHTTPRequestHandler):
        def log_message(self, *_):
            pass

        def do_PATCH(self):
            assert self.path == "/api/v1" + path
            size = int(self.headers["Content-Length"])
            assert 0 < size <= 65_536
            request = Request(
                client.ready["endpoint"] + self.path,
                data=self.rfile.read(size),
                headers=dict(self.headers),
                method="PATCH",
            )
            with client.opener.open(request, timeout=120) as response:
                raw = response.read(65_537)
                assert len(raw) <= 65_536
                observed.update(status=response.status, receipt=json.loads(raw))
            # The application has admitted the real request. No response bytes
            # are delivered to the caller; retry must retain its original intent.
            self.close_connection = True

    server = ThreadingHTTPServer(("127.0.0.1", 0), Drop)
    thread = Thread(target=server.serve_forever, daemon=True)
    thread.start()
    try:
        ready = dict(client.ready, endpoint="http://127.0.0.1:" + str(server.server_port))
        ready.pop("socket", None)
        caller = FileClient(ready)
        try:
            caller.request("PATCH", path, body, revision, key)
        except (RemoteDisconnected, URLError, ConnectionError) as error:
            failure = type(error).__name__
        else:
            raise AssertionError("The caller unexpectedly received the discarded response")
        assert observed["status"] == 202 and observed["receipt"]["state"] == "queued", observed
        return {**observed, "actual_response_discarded": True, "caller_error": failure}
    finally:
        server.shutdown()
        server.server_close()
        thread.join(timeout=10)
        assert not thread.is_alive()
