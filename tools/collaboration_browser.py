"""Observe actual graphical requests without manufacturing application replies."""

import json
from contextlib import contextmanager

from governance_browser import Browser
from governance_http import segment
from playwright.sync_api import expect


class CollaborationBrowser(Browser):
    principal = "fixture_admin"

    def __init__(self, *args):
        self.writes, self.reads = [], []
        super().__init__(*args)

    def session(self):
        self.context.add_cookies(
            [
                {
                    "name": "__Host-openmis",
                    "value": self.fixture.ready["sessions"][self.principal + ":cookie"]["token"],
                    "url": self.fixture.ready["browser_origin"],
                    "secure": True,
                    "httpOnly": True,
                    "sameSite": "Lax",
                }
            ]
        )

    def observe_response(self, request, path, status, headers, body):
        if not path.startswith("/api/v1/entities/"):
            return
        value = json.loads(body)
        if request.method == "GET" and path.startswith("/api/v1/entities/"):
            self.reads.append({"path": path, "status": status, "value": value})
        elif request.method in ("POST", "PATCH", "DELETE") and path.startswith("/api/v1/entities/"):
            self.writes.append(
                {
                    "method": request.method,
                    "path": path,
                    "status": status,
                    "idempotency_key": request.header_value("Idempotency-Key"),
                    "precondition": request.header_value("If-Match"),
                    "body": json.loads(request.post_data) if request.post_data else None,
                    "operation_id": value.get("id"),
                    "state": value.get("state"),
                    "actual_response_lost": self.drop_next_write,
                }
            )


class ObserverBrowser(CollaborationBrowser):
    principal = "fixture_observer"


@contextmanager
def second_session(first):
    instance = first.context.browser
    context = instance.new_context(
        viewport={"width": 1440, "height": 1100}, service_workers="block"
    )
    active = ObserverBrowser(first.fixture, context, instance)
    try:
        yield active
    finally:
        active.release_reads()
        context.unroute_all(behavior="wait")
        context.close()


def open_record(b, record, *, editing=False):
    b.goto("/records/objects/id/" + segment(record["id"]) + ("/edit" if editing else ""))
    if editing:
        expect(b.page.locator(".record-editor")).to_be_visible()
    else:
        expect(b.page.get_by_role("heading", name=record["code"], exact=True)).to_be_visible()


def no_success(page, message="Record saved."):
    expect(page.get_by_text(message, exact=True)).to_have_count(0)


def persistent_drafts(page):
    keys = page.evaluate(
        "({local: Object.keys(localStorage), session: Object.keys(sessionStorage)})"
    )
    assert keys == {"local": [], "session": []}
    return []
