"""Controlled search responses for real WASM navigation tests, not native evidence."""

import copy

from browser_record_forms import RecordForms, entity
from test_browser import problem


class RecordSearch(RecordForms):
    def __init__(self):
        super().__init__()
        self.operations.append("search_entities")
        self.searches = []
        self.index_status = "ready"
        self.empty_results = False
        self.search_error = None
        for identifier, location in [("similar-one", "LAB"), ("similar-two", "OTHER")]:
            record = entity("objects", identifier)
            record.update(code="SAMPLE", placement={"kind": "space", "parent_id": location})
            self.records[("objects", identifier)] = record
        self.records[("objects", "earlier")] = entity("objects", "earlier")
        self.records[("objects", "related")] = entity("objects", "related")
        self.relations = [
            {
                "id": "relation-one",
                "revision": "relation:1",
                "kind": "parent_child",
                "source": {"kind": "objects", "id": "similar-two"},
                "target": {"kind": "objects", "id": "related"},
            }
        ]

    def write(self, h, route, body):
        if route != "search":
            return super().write(h, route, body)
        assert h.headers.get("Idempotency-Key") is None
        self.searches.append(copy.deepcopy(body))
        if self.search_error:
            h.reply(409, problem(409, self.search_error))
            return True
        second = "cursor" in body
        items = [self.records[("objects", k)] for k in ["similar-one", "similar-two"]]
        if not second:
            items = [self.records[("objects", "earlier")]]
        if self.empty_results or self.index_status != "ready":
            items = []
        h.reply(
            200,
            {
                "items": items,
                "page": {
                    "next_cursor": None if second else "second-page",
                    "has_more": not second,
                    "index_status": self.index_status,
                    "index_generation": "fixture-generation",
                },
            },
        )
        return True
