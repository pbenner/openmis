"""Shared form interactions against original responses from the real HTTP service."""

import time

from governance_http import segment
from playwright.sync_api import expect

SCORE = "Measurement score · Größe 測定 — preserve the exact whole number throughout collection and review"
NOTES = "Research notes · Größe 測定"


def pending(b, fixture, client, button="Save record", *, keyboard=False, fault=None):
    start = len(b.mutations)
    control = b.page.get_by_role("button", name=button, exact=True)
    expect(control).to_be_enabled()
    if keyboard:
        control.focus()
        b.page.keyboard.press("Enter")
    else:
        control.click()
    expect(control).to_be_disabled()
    deadline = time.monotonic() + 120
    while len(b.mutations) == start and time.monotonic() < deadline:
        b.page.wait_for_timeout(20)
    assert len(b.mutations) == start + 1, b.mutations[start:]
    submitted = b.mutations[-1]
    assert submitted["status"] == 202 and submitted["state"] == "queued", submitted
    return submitted


def settle(b, fixture, client, submitted, *, message="Record saved.", fault=None):
    result = fixture.dispatch(submitted["operation_id"], fault)
    operation = client.get("/operations/" + segment(submitted["operation_id"]))
    if fault:
        return operation, result
    assert result["dispatch_status"] == "completed" and operation["state"] == "completed", (
        result,
        operation,
    )
    expect(b.page.get_by_text(message, exact=True)).to_be_visible()
    b.actions.append(
        f"Public {submitted['method']} {submitted['path']} completed as {operation['id']}"
    )
    return operation


def guided(b, data, *, editing=None, keyboard=False):
    if editing:
        b.goto("/records/objects/id/" + segment(editing) + "/edit")
        expect(b.page.locator(".record-editor")).to_be_visible()
    else:
        b.goto("/records/objects/create")
    summary = b.page.get_by_text("Process guidance (optional)", exact=True)
    if keyboard:
        summary.focus()
        b.page.keyboard.press("Enter")
    else:
        summary.click()
    choice = b.page.get_by_role(
        "button",
        name="Guided specimen workflow · Measure specimen · Output · FORMS_SPECIMEN",
        exact=True,
    )
    if keyboard:
        choice.focus()
        b.page.keyboard.press("Enter")
    else:
        choice.click()
    expect(b.page.locator(".record-editor")).to_be_visible()
    expect(b.page.get_by_text(data["process"]["revision"], exact=False)).to_be_visible()


def values(b, data, score="9007199254740993", notes="Größe\n測定"):
    page = b.page
    page.get_by_label("Place record in", exact=True).select_option("space")
    page.get_by_label("Accessible destination", exact=True).select_option(data["space"]["id"])
    page.get_by_label(SCORE, exact=True).fill(score)
    page.get_by_label(NOTES, exact=True).fill(notes)
    page.locator('[data-property="FORMS_STAGE"]').get_by_role(
        "button", name="Browse choices"
    ).click()
    page.get_by_label("Quality stage", exact=True).select_option("RECEIVED")


def inputs(page):
    return {
        "score": page.get_by_label(SCORE, exact=True).input_value(),
        "notes": page.get_by_label(NOTES, exact=True).input_value(),
        "stage": page.get_by_label("Quality stage", exact=True).input_value(),
        "placement": page.get_by_label("Accessible destination", exact=True).input_value(),
    }


def record_summary(value):
    return {k: value[k] for k in ("id", "kind", "code", "properties", "placement")}


def detail(b, record):
    b.page.get_by_role("link", name="View saved record", exact=True).click()
    expect(b.page.get_by_role("heading", name=record["code"], exact=True)).to_be_visible()
    expect(b.page.get_by_text(record["id"], exact=True)).to_be_visible()
    expect(
        b.page.get_by_text(
            record["created"]["actor_id"] + " · " + record["created"]["at"], exact=True
        ).first
    ).to_be_visible()


def link(b, fixture, client, target, meaning):
    page = b.page
    page.get_by_label("Relationship meaning", exact=True).select_option(meaning)
    if meaning == "semantic_reference":
        page.get_by_label("Reference property", exact=True).select_option("FORMS_REFERENCE")
    page.get_by_label("Target record identifier", exact=True).fill(target["id"])
    page.get_by_role("button", name="Check target access", exact=True).click()
    submitted = pending(b, fixture, client, "Add relationship", keyboard=True)
    operation = settle(b, fixture, client, submitted, message="Relationship saved.")
    page.locator(".relation-row").get_by_role("link", name=target["id"], exact=True).first.click()
    expect(page.get_by_role("heading", name=target["code"], exact=True)).to_be_visible()
    page.get_by_role("link", name="← Previous record", exact=True).click()
    return operation
