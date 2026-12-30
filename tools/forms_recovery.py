"""Real durable receipt recovery and retained browser input without response substitution."""

import time
from concurrent.futures import ThreadPoolExecutor

from forms_browser import NOTES, SCORE, guided, inputs, pending, values
from forms_fixture import mutation
from forms_readback import expected
from governance_browser import browser
from governance_http import segment
from playwright.sync_api import expect


def failure(page, before):
    expect(page.locator("#record-errors")).to_be_visible()
    after = inputs(page)
    assert before == after
    assert page.get_by_text("Record saved.", exact=True).count() == 0
    return {
        "authorized_inputs_before": before,
        "authorized_inputs_after": after,
        "success_shown": False,
        "message": page.locator("#record-errors").inner_text(),
    }


def state(page, label):
    expect(
        page.get_by_text(
            "Save pending: " + label + ". The final outcome has not yet been published.", exact=True
        )
    ).to_be_visible()
    control = page.get_by_role("button", name="Save record", exact=True)
    expect(control).to_be_disabled()
    assert page.get_by_text("Record saved.", exact=True).count() == 0
    return {"save_enabled": control.is_enabled(), "success_shown": False}


def run(fixture, client, data):
    with browser(fixture) as b:
        page = b.page
        guided(b, data)
        page.get_by_label("Place record in", exact=True).select_option("space")
        page.get_by_label("Accessible destination", exact=True).select_option(data["space"]["id"])
        page.get_by_label(SCORE, exact=True).fill("9")
        page.get_by_label(NOTES, exact=True).fill("Recovery retained · Größe\n測定")
        before = inputs(page)
        page.get_by_role("button", name="Save record", exact=True).click()
        failures = {"required_field": failure(page, before)}
        assert not b.mutations
        values(b, data, "not-an-integer", before["notes"])
        before = inputs(page)
        page.get_by_role("button", name="Save record", exact=True).click()
        failures["datatype"] = failure(page, before)
        assert not b.mutations
        page.get_by_label(SCORE, exact=True).fill("9")
        before = inputs(page)
        b.drop_next_write = True
        page.get_by_role("button", name="Save record", exact=True).click()
        retry = page.get_by_role("button", name="Retry the same request", exact=True)
        expect(retry).to_be_visible()
        failures["network_after_acceptance"] = failure(page, before)
        assert len(b.mutations) == 1 and b.mutations[0]["state"] == "queued"
        retry.click()
        pending_states = {"queued": state(page, "Queued for validation")}
        assert len(b.mutations) == 2
        assert b.mutations[0]["key"] == b.mutations[1]["key"]
        assert b.mutations[0]["body"] == b.mutations[1]["body"]
        assert b.mutations[0]["operation_id"] == b.mutations[1]["operation_id"]
        duplicate_requests = list(b.mutations)
        operation_id = b.mutations[0]["operation_id"]
        dispatched = fixture.dispatch(operation_id, "after_commit_decision")
        assert dispatched["dispatch_status"] == "recovering"
        assert client.get("/operations/" + segment(operation_id))["state"] == "recovering"
        pending_states["recovering"] = state(page, "Recovering")
        resumed = fixture.dispatch(operation_id, resume_decided=True)
        assert resumed["receipt_state"] == "completed"
        expect(page.get_by_text("Record saved.", exact=True)).to_be_visible()
        record = client.get("/operations/" + segment(operation_id))["result"]["value"]
        rows = fixture.reference.rows(
            "openbis_prod",
            "SELECT count(*) AS n FROM samples_all WHERE perm_id='"
            + record["id"].replace("'", "''")
            + "'",
        )
        assert rows == [{"n": 1}]
        guided(b, data, editing=record["id"])
        page.get_by_label(SCORE, exact=True).fill("10")
        submitted = pending(b, fixture, client)
        with ThreadPoolExecutor(max_workers=1) as executor:
            worker = executor.submit(
                fixture.dispatch, submitted["operation_id"], "pause_after_native_commit"
            )
            pending_states["committing"] = state(page, "Committing")
            assert worker.result(timeout=120)["dispatch_status"] == "completed"
        expect(page.get_by_text("Record saved.", exact=True)).to_be_visible()
        guided(b, data, editing=record["id"])
        page.get_by_label(SCORE, exact=True).fill("11")
        before = inputs(page)
        current = client.get("/entities/objects/" + segment(record["id"]))
        mutation(
            fixture,
            client,
            "PATCH",
            "/entities/objects/" + segment(record["id"]),
            {
                "properties": {
                    "FORMS_NOTES": {
                        "kind": "multiline_text",
                        "value": "Concurrent valid update · 測定",
                    }
                }
            },
            current["revision"],
        )
        submitted = pending(b, fixture, client)
        dispatched = fixture.dispatch(submitted["operation_id"])
        failed = client.get("/operations/" + segment(submitted["operation_id"]))
        assert failed["state"] == "failed", (failed, dispatched)
        failures["conflict"] = failure(page, before)
        guided(b, data, editing=record["id"])
        page.get_by_label(SCORE, exact=True).fill("12")
        before = inputs(page)
        fixture.permission_fault()
        try:
            start = len(b.mutations)
            page.get_by_role("button", name="Save record", exact=True).click()
            deadline = time.monotonic() + 120
            while len(b.mutations) == start and time.monotonic() < deadline:
                page.wait_for_timeout(20)
            submitted = b.mutations[-1]
            if submitted["status"] == 202:
                fixture.dispatch(submitted["operation_id"])
            failures["permission"] = failure(page, before)
        finally:
            fixture.permission_fault(restore=True)
        final = client.get("/entities/objects/" + segment(record["id"]))
        assert final["properties"]["FORMS_SCORE"]["value"] == "10"
        b.actions.append(
            "Observed queued, recovering and committing states; restored access after controlled permission revocation"
        )
        b.capture("guided-recoverable-save.png")
        return {
            "client": b.report(),
            "failures": failures,
            "pending": pending_states,
            "duplicate_submit": {
                "native_creations": rows[0]["n"],
                "operation_ids": sorted({v["operation_id"] for v in duplicate_requests}),
                "request_keys": [v["key"] for v in duplicate_requests],
            },
            "completed": {"success_shown": True, "operation_id": operation_id},
            "native_ids": [record["id"]],
            "expected_native": {record["id"]: expected(final)},
        }
