"""Controlled process API for exercising the actual WASM editor and durable state."""

import copy
from urllib.parse import unquote

from test_browser import problem


class Processes:
    def __init__(self):
        self.operations = [
            "list_processes",
            "get_process",
            "get_process_revision",
            "create_process",
            "update_process",
            "publish_process",
        ]
        self.current = None
        self.history = {}
        self.requests = []
        self.receipts = {}
        self.revision = 0
        self.reject = None
        self.drop = False
        self.pending = False
        self.read_status = None
        self.last = None

    def get(self, h, route):
        parts = [unquote(x) for x in route.split("/")]
        if parts[0] == "operations" and len(parts) == 2 and parts[1] in self.receipts:
            h.reply(200, self.receipts[parts[1]])
        elif parts[0] != "processes":
            return False
        elif self.read_status:
            h.reply(self.read_status, problem(self.read_status, "process_unavailable"))
        elif len(parts) == 1:
            h.reply(
                200,
                {
                    "items": [self.current] if self.current else [],
                    "page": {"next_cursor": None, "has_more": False},
                },
            )
        elif len(parts) == 2 and self.current:
            h.reply(200, self.current)
        elif len(parts) == 4 and parts[2] == "revisions" and parts[3] in self.history:
            h.reply(200, self.history[parts[3]])
        else:
            h.reply(404, problem(404, "not_found"))
        return True

    def write(self, h, route, body):
        if not route.startswith("processes"):
            return False
        key, revision = h.headers.get("Idempotency-Key"), h.headers.get("If-Match")
        self.requests.append(
            {"key": key, "revision": revision, "route": route, "body": copy.deepcopy(body)}
        )
        if self.reject:
            h.reply(self.reject, problem(self.reject, "revision_mismatch"))
            return True
        if key in self.receipts:
            h.reply(202, self.receipts[key])
            return True
        if self.current and revision != f'"{self.current["revision"]}"':
            h.reply(412, problem(412, "revision_mismatch"))
            return True
        publish = route.endswith("/publish")
        if publish:
            assert body == {"expected_draft_revision": self.current["revision"]}
            draft = {
                name: self.current[name]
                for name in [
                    "name",
                    "purpose",
                    "workspace",
                    "schema_release_ids",
                    "proposal_ids",
                    "steps",
                ]
            }
        else:
            draft = body
        self.revision += 1
        value = {
            **copy.deepcopy(draft),
            "id": "process-one",
            "revision": f"process:{self.revision}",
            "state": "published" if publish else "draft",
            "published_revision": f"process:{self.revision}"
            if publish
            else (self.current or {}).get("published_revision"),
            "author_id": "actor",
            "updated_at": "2026-12-29T10:00:00Z",
        }
        operation = {
            "id": key,
            "revision": "receipt:1",
            "operation_id": "publish_process"
            if publish
            else ("update_process" if self.current else "create_process"),
            "state": "queued" if self.pending else "completed",
            "accepted_at": "2026-12-29T10:00:00Z",
            "updated_at": "2026-12-29T10:00:00Z",
            "cancellable": self.pending,
        }
        self.last = key, value
        self.receipts[key] = operation
        if not self.pending:
            self.complete()
        if self.drop:
            h.close_connection = True
        else:
            h.reply(202, operation)
        return True

    def complete(self):
        key, value = self.last
        self.current = copy.deepcopy(value)
        self.history[value["revision"]] = copy.deepcopy(value)
        self.receipts[key].update(
            state="completed", cancellable=False, result={"kind": "process", "value": value}
        )
