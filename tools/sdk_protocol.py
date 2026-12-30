"""Bounded JSON-line IPC with installed SDK conformance processes."""

import json
import selectors

MAX_REPLY = 76 * 1024 * 1024


def receive(process, timeout=30):
    with selectors.DefaultSelector() as selector:
        selector.register(process.stdout, selectors.EVENT_READ)
        if not selector.select(timeout):
            raise TimeoutError("SDK driver did not respond within its explicit budget")
    text = process.stdout.readline(MAX_REPLY + 1)
    if not text or len(text) > MAX_REPLY or not text.endswith("\n"):
        raise ValueError("SDK driver returned an incomplete or oversized frame")
    return json.loads(text)
