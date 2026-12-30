"""Exercise the acceptance transport against an actual private HTTP socket."""

import importlib.util
import os
import socket
import threading
from pathlib import Path
from urllib.request import Request

import pytest

SPEC = importlib.util.spec_from_file_location(
    "fixture_transport", Path(__file__).resolve().parents[1] / "tools/fixture_transport.py"
)
transport = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(transport)


def test_private_http_preserves_binary_bytes_and_real_status_on_long_unicode_paths(tmp_path):
    root = tmp_path / ("private native fixture ü " * 6)
    root.mkdir()
    path = root / "http.sock"
    parent = os.open(root, os.O_RDONLY | os.O_DIRECTORY)
    listener = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
    listener.bind(f"/proc/self/fd/{parent}/http.sock")
    os.close(parent)
    listener.listen(1)
    received = []

    def serve():
        with listener:
            connection, _ = listener.accept()
            with connection:
                data = b""
                while b"\r\n\r\n" not in data:
                    data += connection.recv(1024)
                headers, body = data.split(b"\r\n\r\n", 1)
                while len(body) < 4:
                    body += connection.recv(4 - len(body))
                received.append((headers, body))
                connection.sendall(
                    b"HTTP/1.1 206 Partial Content\r\nContent-Length: 4\r\n"
                    b"Content-Range: bytes 0-3/8\r\nConnection: close\r\n\r\n\x00\xffab"
                )

    thread = threading.Thread(target=serve, daemon=True)
    thread.start()
    try:
        request = Request("http://unreachable.invalid/chunk", data=b"\x00\xffab", method="PUT")
        with transport.opener({"socket": str(path)}).open(request, timeout=5) as response:
            assert response.status == 206
            assert response.headers["Content-Range"] == "bytes 0-3/8"
            assert response.read() == b"\x00\xffab"
        thread.join(timeout=5)
        assert not thread.is_alive()
        assert received[0][0].startswith(b"PUT /chunk HTTP/1.1\r\n")
        assert received[0][1] == b"\x00\xffab"
    finally:
        listener.close()


def test_private_http_rejects_relative_socket_paths():
    with pytest.raises(ValueError, match="absolute"):
        transport.opener({"socket": "relative.sock"})
