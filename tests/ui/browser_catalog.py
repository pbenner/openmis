"""Controlled public catalog observations; no approval or native-activation claims."""

import copy
import hashlib
import json
from pathlib import Path
from urllib.parse import parse_qs, unquote, urlsplit

from test_browser import problem


class Catalog:
    def __init__(self, path=None):
        root = Path(__file__).resolve().parents[2]
        source = path or root / "fixtures/metadata/second-provider.bundle.json"
        document = source.read_bytes()
        bundle = json.loads(document)
        package, provenance = bundle["package"], bundle["provenance"]
        self.entry = {
            "id": "fixture-release",
            "provider": "Controlled catalog provider",
            "package_id": package["id"],
            "generation": package["generation"],
            "version": package["version"],
            "source_repository": provenance["sourceUri"],
            "source_revision": provenance["sourceCommit"] or provenance["sourceRelease"],
            "content_digest": hashlib.sha256(document).hexdigest(),
            "authority_ids": ["source-maintainers-fixture"],
            "approval_basis": "upstream_release",
            "availability": "available",
            "required_capabilities": bundle["requiredCapabilities"],
            "proposal_id": None,
        }
        self.release = {"entry": self.entry, "bundle": bundle}
        self.entries = [self.entry]
        self.operations = ["list_schema_catalog", "get_schema_release"]
        self.requests = []
        self.status = None
        self.delay = None
        self.paged = False
        self.oversized = False

    def get(self, handler, route):
        if not route.startswith("schema-catalog"):
            return False
        self.requests.append(route)
        # Snapshot before waiting so a late response can contain former-account data.
        value = copy.deepcopy(self.release)
        if self.delay is not None:
            started, release = self.delay
            started.set()
            release.wait(20)
        if self.status:
            handler.reply(self.status, problem(self.status, "catalog_unavailable"))
        elif self.oversized == "streamed":
            handler.send_response(200)
            handler.send_header("Content-Type", "application/json")
            handler.send_header("Connection", "close")
            handler.end_headers()
            try:
                handler.wfile.write(b" " * (8 * 1024 * 1024 + 1))
            except (BrokenPipeError, ConnectionResetError):
                pass  # The bounded client deliberately aborts the stream.
            handler.close_connection = True
        elif self.oversized:
            handler.send_response(200)
            handler.send_header("Content-Type", "application/json")
            handler.send_header("Content-Length", str(64 * 1024 * 1024 + 1))
            handler.end_headers()
            handler.close_connection = True
        elif route == "schema-catalog":
            query = parse_qs(urlsplit(handler.path).query)
            assert query["limit"] == ["25"]
            second = bool(query.get("cursor"))
            items = copy.deepcopy(self.entries)
            if second:
                assert query["cursor"] == ["opaque+cursor/with space"]
                items[0]["version"] = "2.0.0"
            more = self.paged and not second
            handler.reply(
                200,
                {
                    "items": items,
                    "page": {
                        "has_more": more,
                        "next_cursor": "opaque+cursor/with space" if more else None,
                    },
                },
            )
        elif unquote(route.removeprefix("schema-catalog/")) == self.entry["id"]:
            handler.reply(200, value)
        else:
            handler.reply(404, problem(404, "not_found"))
        return True
