"""Observe and settle public durable operations initiated through either UI."""

import time

from governance_http import segment


def search_ready(page, client):
    """Observe the service's running projection worker without competing for its lease."""
    deadline = time.monotonic() + page.timeout
    while True:
        status = client.get("/capabilities")["search_index_state"]
        if status == "ready":
            return status
        if time.monotonic() >= deadline:
            raise AssertionError("The service search index did not become ready: " + status)
        page.transport.pause(0.25)


def button(name):
    return {"role": "button", "name": name}


def heading(name):
    return {"role": "heading", "name": name}


def label(name):
    return {"label": name}


def pending(page, client, name="Save record", message="Record saved.", *, activate=None):
    before = {item["id"] for item in client.get("/operations?limit=100")["items"]}
    (activate or page.click)(button(name))

    def accepted():
        new = [
            item
            for item in client.get("/operations?limit=100")["items"]
            if item["id"] not in before
        ]
        if not new:
            return None
        assert len(new) == 1, "A single graphical action submitted multiple durable operations"
        return new[0]

    # Listing a mature fixture's operations can itself be slow. Deliver the
    # initial reply before that synchronous oracle read blocks Playwright.
    page.wait(
        lambda: page.evaluate(
            "return Array.from(document.querySelectorAll('a[href]')).some(a => {"
            "const p = decodeURIComponent(new URL(a.href, location.href).pathname);"
            "return p.startsWith('/operations/') && "
            "!arguments[0].includes(p.slice('/operations/'.length)); });",
            [sorted(before)],
        ),
        "The page did not receive a new operation receipt before its independent readback",
    )
    receipt = page.wait(accepted, "Graphical action was not accepted by the service")
    assert receipt["state"] == "queued", receipt["state"]
    assert page.find({"text": message}) is None, "Success was shown before durable publication"
    return receipt


def settle(
    page,
    fixture,
    client,
    receipt,
    message="Record saved.",
    *,
    activate=None,
    status_label="Refresh save status",
):
    # Playwright's synchronous routing shares this test thread. Let the page
    # receive its queued receipt before a long native dispatch blocks that thread.
    page.wait(
        lambda: page.evaluate(
            "return Array.from(document.querySelectorAll('a[href]')).some(a => "
            "decodeURIComponent(new URL(a.href, location.href).pathname) === "
            "'/operations/' + arguments[0]);",
            [receipt["id"]],
        ),
        "The page did not receive the accepted operation receipt before dispatch",
    )
    dispatched = fixture.dispatch(receipt["id"])
    completed = client.get("/operations/" + segment(receipt["id"]))
    assert dispatched["dispatch_status"] == "completed" and completed["state"] == "completed"
    notice = {
        "text": "Operation status is temporarily unavailable. The save is still unresolved; refresh its status."
    }
    outcome = page.wait(
        lambda: (
            "completed"
            if page.find({"text": message})
            else "refresh"
            if page.find(notice)
            else None
        ),
        "The completed operation did not display its outcome or a recoverable status error",
    )
    if outcome == "refresh":
        # A canonical read can briefly be unavailable while a real mutation is
        # committing. Use the offered status action once, after independent
        # completion, without replaying or replacing the mutation.
        (activate or page.click)(button(status_label))
        page.visible({"text": message})
    return completed


def submit(
    page,
    fixture,
    client,
    name="Save record",
    message="Record saved.",
    *,
    activate=None,
    status_label="Refresh save status",
):
    receipt = pending(page, client, name, message, activate=activate)
    return settle(
        page,
        fixture,
        client,
        receipt,
        message,
        activate=activate,
        status_label=status_label,
    )
