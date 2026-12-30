"""Real lifecycle confirmations, pending receipts, denials and Java readback."""

import time

from collaboration_browser import CollaborationBrowser, no_success, open_record
from collaboration_lifecycle import compare_state, observed
from collaboration_native import create, fault, path
from collaboration_recovery import history, multiset
from forms_fixture import mutation
from governance_browser import browser
from governance_http import segment
from playwright.sync_api import expect

CONFIRM = "I have reviewed the consequences for this record and its related records."
MESSAGES = {
    "delete": "Record moved to trash. Native deletion-batch rules were applied.",
    "restore": "Record restored. Native deletion-batch rules were applied.",
}


def submit(b, action):
    panel = b.page.locator(".record-lifecycle")
    label = "Delete record" if action == "delete" else "Restore record"
    expect(panel).to_be_visible()
    consequence = panel.locator(".notice").inner_text()
    assert (
        "moves the record to trash" if action == "delete" else "restores the native deletion batch"
    ) in consequence
    expect(panel.get_by_role("button", name=label, exact=True)).to_be_disabled()
    panel.get_by_label(CONFIRM, exact=True).focus()
    b.page.keyboard.press("Space")
    start = len(b.writes)
    panel.get_by_role("button", name=label, exact=True).focus()
    b.page.keyboard.press("Enter")
    expect(
        b.page.get_by_role("button", name="Refresh lifecycle status", exact=True)
    ).to_be_visible()
    assert len(b.writes) == start + 1
    request = b.writes[-1]
    assert request["status"] == 202 and request["state"] == "queued", request
    no_success(b.page, MESSAGES[action])
    return request, consequence


def run(fixture, client, data):
    record = create(fixture, client, data)
    record = mutation(
        fixture,
        client,
        "PATCH",
        path(record),
        {
            "properties": {"FORMS_SCORE": {"kind": "integer", "value": "9007199254741015"}},
        },
        record["revision"],
    )["result"]["value"]
    original_history = history(fixture, record["id"])
    assert original_history
    protected = create(fixture, client, data)
    fault(
        fixture,
        {
            "kind": "canonical_drift",
            "record": protected["id"],
            "dimension": "lifecycle",
            "destination": None,
        },
    )
    reports, actions = [], {}
    for action in ("delete", "restore"):
        with browser(fixture, browser_type=CollaborationBrowser) as b:
            if action == "delete":
                open_record(b, protected)
                before = fixture.preserve()
                submitted, _ = submit(b, action)
                fixture.dispatch(submitted["operation_id"])
                failed = client.get("/operations/" + segment(submitted["operation_id"]))
                assert failed["state"] == "failed" and failed["error"]["status"] == 403
                expect(b.page.get_by_role("alert").first).to_be_visible()
                no_success(b.page, MESSAGES[action])
                after = fixture.preserve()
                assert before == after
                denied = {
                    "success_shown": False,
                    "message_visible": True,
                    "native_state": {"before": before, "after": after},
                }
            open_record(b, record)
            submitted, consequence = submit(b, action)
            fixture.dispatch(submitted["operation_id"])
            receipt = client.get("/operations/" + segment(submitted["operation_id"]))
            assert receipt["state"] == "completed", receipt
            expect(b.page.get_by_text(MESSAGES[action], exact=True)).to_be_visible()
            current, intervals, relations = observed(fixture, client, record)
            assert current["lifecycle"] == ("trashed" if action == "delete" else "active")
            # The UI reload follows its completed receipt; await that actual read.
            deadline = time.monotonic() + 120
            while time.monotonic() < deadline:
                readbacks = [
                    r["value"]
                    for r in b.reads
                    if r["path"] == "/api/v1" + path(record) and r["status"] == 200
                ]
                if readbacks and readbacks[-1] == current:
                    break
                b.page.wait_for_timeout(20)
            assert readbacks[-1] == current
            b.actions.append(
                "Confirm "
                + action
                + "; distinguish its pending receipt from the committed lifecycle"
            )
            b.capture("lifecycle-" + action + ".png")
            reports.append(b.report())
        fixture.leave()
        checked = compare_state(fixture, current, intervals, relations, original_history, receipt)
        actions[action] = {
            "consequences_visible": True,
            "consequences": consequence,
            "explicit_user_confirmation": True,
            "pending_success_shown": False,
            "operation_state": receipt["state"],
            "completed_success_shown": True,
            "state_matches_public_readback": True,
            "native_readback": checked["record"],
            "native_history": checked["history"],
            "native_trash": checked.get("trash_api"),
            "get_samples_omits_trashed_record": checked.get(
                "get_samples_omits_trashed_record", False
            ),
        }
        if action == "delete":
            fixture.enter()
            client.rebind(fixture.ready)
    assert not multiset(original_history) - multiset(history(fixture, record["id"]))
    assert reports[0]["version"] == reports[1]["version"]
    graphical = dict(
        reports[0],
        actions=reports[0]["actions"] + reports[1]["actions"],
        requests=reports[0]["requests"] + reports[1]["requests"],
    )
    return {
        "client": graphical,
        "actions": actions,
        "denied_action": denied,
        "history_preserved": True,
    }
