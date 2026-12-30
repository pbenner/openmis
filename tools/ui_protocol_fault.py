"""One explicit negative-test fault; never used as positive service evidence."""

import hashlib
import json


def unsupported_version(path, status, headers, body, observations):
    if path != "/api/v1/capabilities" or status != 200 or len(body) > 1024 * 1024:
        raise ValueError("Version faults require an original bounded capabilities response")
    value = json.loads(body)
    if not isinstance(value, dict) or value.get("api_version") != "1":
        raise ValueError("The negative fixture requires the actual supported contract first")
    value["api_version"] = "999"
    delivered = json.dumps(value, separators=(",", ":")).encode()
    selected = {k: v for k, v in headers.items() if k.lower() not in {"content-length", "etag"}}
    selected["Content-Length"] = str(len(delivered))
    observations.append(
        {
            "kind": "unsupported_api_version",
            "path": path,
            "original_version": "1",
            "delivered_version": "999",
            "original_sha256": hashlib.sha256(body).hexdigest(),
            "delivered_sha256": hashlib.sha256(delivered).hexdigest(),
            "positive_service_evidence": False,
        }
    )
    return selected, delivered
