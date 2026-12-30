"""Real HTTP over a private fixture socket, without publishing a container port."""

import http.client
import os
import socket
from pathlib import Path
from urllib.request import HTTPHandler, ProxyHandler, build_opener


class UnixConnection(http.client.HTTPConnection):
    def __init__(self, path, *args, **kwargs):
        super().__init__(*args, **kwargs)
        self.path = Path(path)

    def connect(self):
        # A directory descriptor keeps long configured roots usable within the
        # kernel's short AF_UNIX pathname limit. No process-wide chdir is needed.
        parent = os.open(self.path.parent, os.O_RDONLY | os.O_DIRECTORY | os.O_NOFOLLOW)
        try:
            connected = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
            connected.settimeout(self.timeout)
            try:
                connected.connect(f"/proc/self/fd/{parent}/{self.path.name}")
            except BaseException:
                connected.close()
                raise
            self.sock = connected
        finally:
            os.close(parent)


class UnixHandler(HTTPHandler):
    def __init__(self, path):
        super().__init__()
        if not Path(path).is_absolute():
            raise ValueError("An absolute private service socket is required")
        self.path = path

    def http_open(self, request):
        return self.do_open(lambda *a, **k: UnixConnection(self.path, *a, **k), request)


def opener(ready, *handlers):
    selected = [ProxyHandler({}), *handlers]
    if ready.get("socket"):
        selected.append(UnixHandler(ready["socket"]))
    return build_opener(*selected)
