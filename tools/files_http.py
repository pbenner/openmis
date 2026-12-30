"""Bounded real transfer requests; only public HTTP allocates application state."""

import hashlib
import json
import uuid
from urllib.error import HTTPError
from urllib.request import Request

from governance_http import Client, segment

CHUNK_BYTES = 8_388_608


class FileClient(Client):
    def raw(self, method, path, body=None, headers=None, *, budget=16_777_216):
        selected = {"Authorization": "Bearer " + self.session["token"], **(headers or {})}
        request = Request(
            self.ready["endpoint"] + "/api/v1" + path, data=body, headers=selected, method=method
        )
        try:
            response = self.opener.open(request, timeout=120)
        except HTTPError as error:
            response = error
        with response:
            raw = response.read(budget + 1)
            if len(raw) > budget:
                raise ValueError("File fixture response exceeds the configured byte budget")
            status, received = response.status, dict(response.headers)
        self.observations.append(
            {
                "method": method,
                "path": path,
                "status": status,
                "response_bytes": len(raw),
                "request_bytes": len(body or b""),
                "sha256": hashlib.sha256(raw).hexdigest(),
            }
        )
        return status, received, raw

    def request(self, method, path, body=None, revision=None, key=None):
        headers = {"Accept": "application/json"}
        data = None
        if method not in {"GET", "HEAD"}:
            headers["Idempotency-Key"] = key or str(uuid.uuid4())
        if body is not None:
            data = json.dumps(body, separators=(",", ":")).encode()
            headers["Content-Type"] = "application/json"
        if revision is not None:
            headers["If-Match"] = '"' + revision + '"'
        status, self.last_headers, raw = self.raw(method, path, data, headers)
        return status, json.loads(raw) if raw else None

    def chunk(self, transfer, index, data, *, sha256=None, **headers):
        selected = {
            "Content-Type": "application/octet-stream",
            "X-Chunk-Sha256": sha256 or hashlib.sha256(data).hexdigest(),
            **headers,
        }
        return self.raw(
            "PUT", "/transfers/" + segment(transfer["id"]) + f"/chunks/{index}", data, selected
        )

    def finalize(self, fixture, transfer, checksums, *, key=None):
        status, receipt = self.request(
            "POST",
            "/transfers/" + segment(transfer["id"]) + "/finalize",
            {"manifest_revision": transfer["revision"], "file_checksums": checksums},
            transfer["revision"],
            key,
        )
        assert status == 202, (status, receipt)
        if receipt["state"] == "queued":
            outcome = fixture.dispatch(receipt["id"])
            assert outcome["dispatch_status"] == "completed", outcome
            receipt = self.get("/operations/" + segment(receipt["id"]))
        assert receipt["state"] == "completed", receipt
        return receipt
