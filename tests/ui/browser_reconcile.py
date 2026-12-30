"""Controlled permission/conflict changes for the shared record editor."""

import copy
import threading
from urllib.parse import unquote

from browser_record_forms import RecordForms, entity
from test_browser import problem


class Reconciliation(RecordForms):
    def __init__(self):
        super().__init__()
        self.records[("objects", "OWNER")] = entity(
            "objects",
            "OWNER",
            {
                "QUALITY_SCORE": {"kind": "integer", "value": "7"},
                "NOTES": {"kind": "multiline_text", "value": "original note"},
            },
        )
        self.denied = False
        self.operation_denied = False
        self.fail_read = False
        self.block_read = False
        self.read_started = threading.Event()
        self.release_read = threading.Event()

    def get(self, h, route):
        parts = [unquote(x) for x in route.split("/")]
        if parts == ["entities", "objects", "OWNER"] and self.fail_read:
            self.fail_read = False
            h.reply(503, problem(503, "temporarily_unavailable"))
            return True
        if parts == ["entities", "objects", "OWNER"] and self.block_read:
            self.block_read = False
            snapshot = copy.deepcopy(self.records[("objects", "OWNER")])
            self.read_started.set()
            self.release_read.wait(10)
            h.reply(200, snapshot)
            return True
        if self.denied and parts == ["entities", "objects", "OWNER"]:
            h.reply(404, problem(404, "not_found"))
            return True
        if self.operation_denied and parts[0] == "operations":
            h.reply(403, problem(403, "forbidden"))
            return True
        return super().get(h, route)

    def advance(self, hidden=False):
        record = self.records[("objects", "OWNER")]
        record["revision"] = "record:newer"
        record["properties"]["QUALITY_SCORE"]["value"] = "9007199254740993"
        record["properties"]["NOTES"]["value"] = "other researcher note"
        if hidden:
            self.definition["revision"] = "type:newer"
            for field in self.definition["assignments"]:
                if field["property_code"] == "NOTES":
                    field["visible"] = False
                    field["editable"] = False
            del record["properties"]["NOTES"]

    def write(self, h, route, body):
        parts = [unquote(x) for x in route.split("/")]
        if h.command == "PATCH" and len(parts) == 3 and parts[0] == "entities":
            expected = '"' + self.records[(parts[1], parts[2])]["revision"] + '"'
            status = (
                404 if self.denied else (412 if h.headers.get("If-Match") != expected else None)
            )
            if status:
                self.requests.append(
                    {
                        "key": h.headers.get("Idempotency-Key"),
                        "revision": h.headers.get("If-Match"),
                        "body": copy.deepcopy(body),
                        "route": route,
                    }
                )
                h.reply(
                    status, problem(status, "not_found" if status == 404 else "revision_mismatch")
                )
                return True
        return super().write(h, route, body)
