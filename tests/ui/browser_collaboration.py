"""Controlled lifecycle/history API for shared WASM checks, not native evidence."""

import copy
import json
from urllib.parse import parse_qs, unquote, urlsplit

from browser_record_forms import STAMP, RecordForms, entity
from test_browser import problem


class Collaboration(RecordForms):
    def __init__(self):
        super().__init__()
        self.operations += ["list_history", "delete_entity", "restore_entity"]
        self.records[("objects", "OWNER")] = entity("objects", "OWNER")
        self.pending_lifecycle = None
        self.reject_lifecycle = None
        self.deny_history = False
        self.lifecycle_effects = 0
        self.history = [
            {
                "id": "native-interval",
                "entity": {"kind": "objects", "id": "OWNER"},
                "actor_id": None,
                "at": STAMP,
                "action": "native_property_interval",
                "changes": [],
                "native_metadata": json.dumps(
                    {
                        "representation": "validity_interval",
                        "valid_from": STAMP,
                        "valid_until": None,
                        "state": {
                            "code": "COUNTS",
                            "datatype": "ARRAY_INTEGER",
                            "value": {
                                "kind": "native_array",
                                "values": [9007199254740993, None, ""],
                            },
                        },
                    }
                ),
            },
            {
                "id": "earlier-interval",
                "entity": {"kind": "objects", "id": "OWNER"},
                "actor_id": "earlier-researcher",
                "at": STAMP,
                "action": "native_property_interval",
                "changes": [],
                "native_metadata": json.dumps(
                    {
                        "representation": "validity_interval",
                        "valid_from": STAMP,
                        "valid_until": STAMP,
                        "state": {
                            "code": "NOTES",
                            "datatype": "VARCHAR",
                            "value": {"kind": "native_text", "value": "Earlier preserved value"},
                        },
                    }
                ),
            },
        ]

    def get(self, h, route):
        parts = [unquote(x) for x in route.split("/")]
        if parts == ["entities", "objects", "OWNER", "history"]:
            if self.deny_history:
                h.reply(404, problem(404, "not_found"))
                return True
            query = parse_qs(urlsplit(h.path).query)
            offset = int(query.get("cursor", ["0"])[0])
            more = offset + 1 < len(self.history)
            h.reply(
                200,
                {
                    "items": copy.deepcopy(self.history[offset : offset + 1]),
                    "page": {"has_more": more, "next_cursor": str(offset + 1) if more else None},
                },
            )
            return True
        return super().get(h, route)

    def write(self, h, route, body):
        parts = [unquote(x) for x in route.split("/")]
        deleting = h.command == "DELETE" and parts == ["entities", "objects", "OWNER"]
        restoring = h.command == "POST" and parts == ["entities", "objects", "OWNER", "restore"]
        if not (deleting or restoring):
            return super().write(h, route, body)
        key = h.headers.get("Idempotency-Key")
        self.requests.append(
            {"key": key, "revision": h.headers.get("If-Match"), "body": body, "route": route}
        )
        if key in self.receipts:
            h.reply(202, self.receipts[key])
            return True
        record = self.records[("objects", "OWNER")]
        assert h.headers.get("If-Match") == f'"{record["revision"]}"'
        assert body is None if deleting else body == {}
        if self.reject_lifecycle:
            h.reply(self.reject_lifecycle, problem(self.reject_lifecycle, "native_rejected"))
            return True
        operation = {
            "id": key,
            "revision": "q:1",
            "operation_id": "delete_entity" if deleting else "restore_entity",
            "state": "queued",
            "accepted_at": STAMP,
            "updated_at": STAMP,
            "cancellable": True,
        }
        self.receipts[key] = operation
        self.pending_lifecycle = operation, deleting
        if not self.pending:
            self.finish_lifecycle()
        if self.drop:
            self.drop = False
            h.close_connection = True
        else:
            h.reply(202, operation)
        return True

    def finish_lifecycle(self, rejected=None):
        operation, deleting = self.pending_lifecycle
        self.pending_lifecycle = None
        operation.update(revision="operation:2", cancellable=False)
        if rejected:
            operation.update(state="failed", error=problem(rejected, "native_rejected"))
            return
        self.lifecycle_effects += 1
        record = self.records[("objects", "OWNER")]
        record["revision"] = f"record:{self.lifecycle_effects + 1}"
        record["lifecycle"] = "trashed" if deleting else "active"
        operation.update(
            state="completed",
            result=(
                {
                    "kind": "deletion",
                    "value": {"target_type": "objects", "target_id": "OWNER", "purged": False},
                }
                if deleting
                else {"kind": "entity", "value": copy.deepcopy(record)}
            ),
        )
