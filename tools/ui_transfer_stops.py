"""Graphical cancellation and re-selection after actual transfer expiry cleanup."""

from datetime import datetime

from governance_http import segment
from ui_actions import button, heading
from ui_records import record_route
from ui_transfer_metrics import install, snapshot


def stopped_transfers(fixture, client, connected, owner, select, transfer):
    page, phases = connected.page, []
    source = fixture.root / "small cancellation ü.txt"
    source.write_bytes(b"Original native chooser cancellation fixture")

    def begin():
        page.goto(record_route(owner))
        page.visible(heading("Metadata"))
        page.click({"role": "link", "name": "Attach files here"})
        page.visible(heading("Destination"))
        install(page)
        select(connected, source)
        page.click(button("Start or resume staging"))
        page.contains({"css": "#transfer-error"}, "All selected files are staged and verified")
        return transfer(page, client)

    cancelled = begin()
    page.click(button("Cancel transfer"))
    page.visible({"text": "Cancelled before publication"})
    final = client.get("/transfers/" + segment(cancelled["id"]))
    assert final["state"] == "cancelled" and not final["published_resources"]
    assert page.find({"text": "Published successfully"}) is None
    page.screenshot(fixture.root / "native-transfer-cancelled.png")
    phases.append(snapshot(page))
    expired = begin()
    deadline = datetime.fromisoformat(expired["expires_at"].replace("Z", "+00:00")).timestamp()
    maintenance = fixture.maintenance(int(deadline), expire=True)
    assert maintenance["expiry"]["stopped"] >= 1
    page.click(button("Refresh transfer status"))
    page.visible({"text": "Staging expired; start a new transfer"})
    terminal = client.get("/transfers/" + segment(expired["id"]))
    assert terminal["state"] == "expired" and not terminal["published_resources"]
    assert page.disabled(button("Start or resume staging"))
    assert page.find({"text": "Published successfully"}) is None
    phases.append(snapshot(page))
    page.click({"role": "link", "name": "Start a new transfer"})
    page.visible(heading("Destination"))
    install(page)
    page.visible({"text": "0 local files selected"})
    select(connected, source)
    page.click(button("Start or resume staging"))
    page.contains({"css": "#transfer-error"}, "All selected files are staged and verified")
    replacement = transfer(page, client)
    assert replacement["id"] != expired["id"]
    page.click(button("Cancel transfer"))
    page.visible({"text": "Cancelled before publication"})
    phases.append(snapshot(page))
    return {
        "cancel_before_commit": {
            "passed": True,
            "transfer_id": cancelled["id"],
            "published_resources": [],
        },
        "expiry_reselect": {
            "passed": True,
            "expired_id": expired["id"],
            "new_id": replacement["id"],
            "maintenance": maintenance,
            "clock_scope": "Explicit expiry evaluation time; service wall clock unchanged",
        },
    }, phases
