"""Discard restricted editor/history state, including late original responses."""

import time

from collaboration_browser import CollaborationBrowser, no_success, open_record, persistent_drafts
from collaboration_browser_lifecycle import CONFIRM
from collaboration_native import create, path
from forms_browser import NOTES, SCORE, pending
from forms_fixture import mutation
from governance_browser import browser
from governance_http import segment
from playwright.sync_api import expect


def wait_held(b):
    deadline = time.monotonic() + 120
    while not b.held_reads and time.monotonic() < deadline:
        b.page.wait_for_timeout(20)
    assert b.held_reads and all(status == 200 for _, status, _, _ in b.held_reads)


def cleared(b):
    expect(b.page.get_by_label(NOTES, exact=True)).to_have_count(0)
    expect(b.page.locator(".file-history")).to_have_count(0)
    expect(b.page.locator(".record-reconciliation")).to_have_count(0)
    expect(b.page.get_by_role("button", name="Reload and compare", exact=True)).to_have_count(0)
    expect(b.page.get_by_text("restricted local draft", exact=False)).to_have_count(0)
    no_success(b.page)


def evidence(b, before, after):
    assert before == after
    cleared(b)
    return {
        "save_succeeded": False,
        "success_shown": False,
        "restricted_fields_visible": False,
        "restricted_history_visible": False,
        "reconcile_action_available": False,
        "late_response_restored_restricted_state": False,
        "successful_history_entries_added": 0,
        "native_state": {"before": before, "after": after},
        "browser_persistent_drafts": persistent_drafts(b.page),
    }


def access(fixture, client, data, b):
    record = create(fixture, client, data)
    open_record(b, record, editing=True)
    b.page.get_by_label(NOTES, exact=True).fill("restricted local draft")
    fixture.permission_fault()
    try:
        before = fixture.preserve()
        b.page.get_by_role("button", name="Save record", exact=True).click()
        expect(b.page.get_by_role("alert").first).to_be_visible()
        cleared(b)
        assert b.writes[-1]["status"] == 404
        assert fixture.preserve() == before
    finally:
        fixture.permission_fault(restore=True)
    # A distinct pending history response was obtained while authorized. A
    # subsequent denied lifecycle request must invalidate its mounted owner.
    open_record(b, record)
    expect(b.page.locator(".file-history").get_by_role("listitem").first).to_be_visible()
    b.hold_read_prefix = "/api/v1" + path(record) + "/history"
    b.page.get_by_role("button", name="Refresh record history", exact=True).click()
    wait_held(b)
    fixture.permission_fault()
    try:
        assert fixture.preserve() == before
        panel = b.page.locator(".record-lifecycle")
        panel.get_by_label(CONFIRM, exact=True).check()
        panel.get_by_role("button", name="Delete record", exact=True).click()
        expect(b.page.get_by_role("heading", name="Record unavailable", exact=True)).to_be_visible()
        assert b.writes[-1]["status"] == 404
        b.release_reads()
        b.page.wait_for_timeout(300)
        observed = evidence(b, before, fixture.preserve())
    finally:
        b.release_reads()
        fixture.permission_fault(restore=True)
    assert client.get(path(record)) == record
    b.actions.append(
        "Revoke native access; clear the draft and invalidate a late previously authorized history response"
    )
    return observed


def session(fixture, client, data, b):
    record = create(fixture, client, data)
    open_record(b, record, editing=True)
    b.page.get_by_label(NOTES, exact=True).fill("restricted local draft")
    b.page.get_by_label(SCORE, exact=True).fill("9007199254741017")
    mutation(
        fixture,
        client,
        "PATCH",
        path(record),
        {
            "properties": {"FORMS_SCORE": {"kind": "integer", "value": "9007199254741019"}},
        },
        record["revision"],
    )
    before = fixture.preserve()
    submitted = pending(b, fixture, client)
    fixture.dispatch(submitted["operation_id"])
    failed = client.get("/operations/" + segment(submitted["operation_id"]))
    assert failed["state"] == "failed" and failed["error"]["status"] == 412
    expect(b.page.get_by_role("button", name="Reload and compare", exact=True)).to_be_visible()
    b.hold_read_prefix = "/api/v1" + path(record)
    b.page.get_by_role("button", name="Reload and compare", exact=True).click()
    wait_held(b)
    b.page.get_by_role("button", name="Sign out", exact=True).click()
    expect(
        b.page.get_by_role("heading", name="Sign in to your workspace", exact=True)
    ).to_be_visible()
    assert any(
        r["method"] == "DELETE" and r["path"] == "/api/v1/auth/session" and r["status"] == 204
        for r in b.requests
    )
    b.release_reads()
    b.page.wait_for_timeout(300)
    observed = evidence(b, before, fixture.preserve())
    b.goto("/records/objects/id/" + segment(record["id"]) + "/edit")
    expect(
        b.page.get_by_role("heading", name="Sign in to your workspace", exact=True)
    ).to_be_visible()
    assert any(r["path"] == "/api/v1/auth/session" and r["status"] == 401 for r in b.requests)
    cleared(b)
    b.actions.append(
        "Revoke the actual browser session on logout while an authorized reload is held; reject its late result"
    )
    return observed


def run(fixture, client, data):
    with browser(fixture, browser_type=CollaborationBrowser) as b:
        revoked_access = access(fixture, client, data, b)
        revoked_session = session(fixture, client, data, b)
        graphical = b.report()
    return {
        "client": graphical,
        "access_revoked": revoked_access,
        "session_revoked": revoked_session,
    }
