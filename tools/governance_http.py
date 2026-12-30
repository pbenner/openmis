"""Bounded real HTTP client for governance acceptance; never mocks responses."""

import json
import time
import uuid
from urllib.error import HTTPError
from urllib.parse import quote
from urllib.request import Request

from fixture_transport import opener


def segment(value):
    return quote(value, safe="")


class Client:
    def __init__(self, ready, principal="fixture_admin"):
        self.observations = []
        self.rebind(ready, principal)

    def rebind(self, ready, principal="fixture_admin"):
        self.ready = ready
        self.session = ready["sessions"][principal + ":bearer"]
        self.opener = opener(ready)

    def request(self, method, path, body=None, revision=None, key=None):
        headers = {"Authorization": "Bearer " + self.session["token"], "Accept": "application/json"}
        data = None
        if body is not None:
            data = json.dumps(body, separators=(",", ":")).encode()
            headers.update(
                {"Content-Type": "application/json", "Idempotency-Key": key or str(uuid.uuid4())}
            )
        if revision is not None:
            headers["If-Match"] = '"' + revision + '"'
        request = Request(
            self.ready["endpoint"] + "/api/v1" + path, data=data, headers=headers, method=method
        )
        try:
            response = self.opener.open(request, timeout=120)
        except HTTPError as error:
            response = error
        with response:
            raw = response.read(193 * 1024 * 1024)
            if len(raw) >= 193 * 1024 * 1024:
                raise ValueError("HTTP response exceeds acceptance budget")
            value = json.loads(raw)
            status, etag = response.status, response.headers.get("ETag")
        self.observations.append(
            {"method": method, "path": path, "status": status, "etag": etag, "bytes": len(raw)}
        )
        return status, value

    def get(self, path):
        status, value = self.request("GET", path)
        if status != 200:
            raise AssertionError(f"GET {path}: {status}, {value.get('code')}")
        return value

    def submit(self, method, path, body, revision=None):
        status, receipt = self.request(method, path, body, revision)
        if status not in (200, 201, 202):
            raise AssertionError(f"{method} {path}: {status}, {receipt.get('code')}")
        return self.receipt(receipt)

    def receipt(self, receipt):
        deadline = time.monotonic() + 120
        while receipt["state"] not in ("completed", "failed", "rejected"):
            if time.monotonic() >= deadline:
                raise AssertionError("Operation did not reach a terminal state")
            time.sleep(0.05)
            receipt = self.get("/operations/" + segment(receipt["id"]))
        if receipt["state"] != "completed":
            raise AssertionError(f"Operation {receipt['id']} ended {receipt['state']}")
        return receipt["result"]["value"]

    def proposal(self, release, bundle=None, bases=None):
        return self.submit(
            "POST",
            "/schema-proposals",
            {
                "title": "Governance acceptance candidate",
                "rationale": "Controlled fixture source contribution",
                "base_schema_release_ids": bases or [release["id"]],
                "candidate_bundle": bundle or release["bundle"],
            },
        )

    def review(self, proposal, uris):
        return self.submit(
            "POST",
            "/schema-proposals/" + segment(proposal["id"]) + "/review-checks",
            {
                "candidate_revision": proposal["candidate_revision"],
                "evidence_uris": uris,
            },
            proposal["revision"],
        )

    def preview(self, source, model_revision):
        return self.submit(
            "POST",
            "/model-previews",
            {
                "source": source,
                "expected_model_revision": model_revision,
            },
        )
