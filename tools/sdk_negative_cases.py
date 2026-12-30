"""Actual unauthorized and saturated native responses through typed SDK methods."""

import json
import time
from contextlib import contextmanager

from fixture_transport import UnixConnection
from sdk_service_cases import authentication

BOOTSTRAP_AUTH = {"get_session", "refresh_session", "delete_session", "get_capabilities"}


def revoked(client):
    calls = dict(client.invocations)
    for name, request in calls.items():
        if name not in BOOTSTRAP_AUTH:
            continue
        status, _, raw = client.raw(**request)
        problem = json.loads(raw)
        assert status == 401 and problem["status"] == 401, (name, status)
    request = dict(calls["create_session"])
    body = json.loads(request["body"])
    body["provider_id"] = "unregistered-sdk-provider"
    request["body"] = json.dumps(body).encode()
    status, _, _ = client.raw(**request)
    assert status in (400, 401, 422), ("create_session", status)
    status, _, _ = client.raw(**calls["complete_session"])
    assert status in (400, 401, 409), ("complete_session", status)


@contextmanager
def occupied_admission(fixture):
    # Hold the real server's sixteen configured request permits while its bounded
    # body reader awaits complete JSON. No operation reaches mutation admission.
    sockets = []
    try:
        for _ in range(16):
            connection = UnixConnection(fixture.ready["socket"], "fixture", timeout=10)
            connection.connect()
            connection.sock.sendall(
                b"POST /api/v1/entities/objects HTTP/1.1\r\nHost: fixture\r\nContent-Type: application/json\r\nContent-Length: 32\r\nConnection: close\r\n\r\n{"
            )
            sockets.append(connection)
        # Every request uses the same local listener. This allows its event loop
        # to acquire the permits before the separately measured SDK requests.
        time.sleep(0.1)
        yield
    finally:
        for connection in sockets:
            connection.close()


def run(fixture, clients):
    for client in clients.values():
        print("Native SDK negative responses:", client.surface, flush=True)
        authentication(fixture, client, after_logout=revoked)
        client.get("/capabilities")
        # A 401 deliberately invalidates capability negotiation. Keep every
        # protected operation directed at its own route by using real admission
        # exhaustion, which does not invalidate the client's negotiated catalog.
        # Logout/capability calls clear local state and therefore run last.
        requests = dict(client.invocations)
        covered = {
            call["operation"]
            for call in client.calls
            if call["outcome"] == "problem" and call["typed_problem_preserved"] is True
        }
        # Preserve the more specific authorization, validation and revision
        # failures already measured by the workflows. Admission exhaustion fills
        # only missing default-Problem cases; it need not resend large reviewed
        # bundles whose conditional rejection has already been verified.
        names = sorted(
            requests.keys() - covered,
            key=lambda name: (name in {"delete_session", "get_capabilities"}, name),
        )
        for name in names:
            until = time.monotonic() + 10
            while client.request("GET", "/health")[0] != 200:
                assert time.monotonic() < until, "Native request permits did not recover"
                time.sleep(0.01)
            with occupied_admission(fixture):
                assert client.request("GET", "/health")[0] == 429
                status, _, raw = client.raw(**requests[name])
                problem = json.loads(raw)
                assert status == 429 and problem["status"] == 429, (name, status)
    for client in clients.values():
        until = time.monotonic() + 10
        while client.request("GET", "/health")[0] != 200:
            assert time.monotonic() < until, "Native request permits did not recover"
            time.sleep(0.01)
