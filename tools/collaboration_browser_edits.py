"""Independent real browser sessions, explicit reconciliation and exact retries."""

from collaboration_browser import CollaborationBrowser, no_success, open_record, second_session
from collaboration_native import create, path, readback, second_writer
from collaboration_recovery import history, multiset
from forms_browser import NOTES, SCORE, pending, settle
from governance_browser import browser
from governance_http import segment
from playwright.sync_api import expect


def reconciliation(fixture, client, data):
    record = create(fixture, client, data)
    with (
        second_writer(fixture, data) as other,
        browser(fixture, browser_type=CollaborationBrowser) as a,
        second_session(a) as b,
    ):
        open_record(a, record, editing=True)
        open_record(b, record, editing=True)
        b.page.get_by_label(SCORE, exact=True).fill("9007199254741011")
        entered = {"score": b.page.get_by_label(SCORE, exact=True).input_value()}
        a.page.get_by_label(NOTES, exact=True).fill("Independent first editor · Größe 測定")
        submitted = pending(a, fixture, client)
        winner = settle(a, fixture, client, submitted)
        submitted = pending(b, fixture, other)
        fixture.dispatch(submitted["operation_id"])
        failed = other.get("/operations/" + segment(submitted["operation_id"]))
        assert failed["state"] == "failed" and failed["error"]["status"] == 412
        expect(b.page.get_by_role("button", name="Reload and compare", exact=True)).to_be_visible()
        no_success(b.page)
        retained = {"score": b.page.get_by_label(SCORE, exact=True).input_value()}
        assert entered == retained
        stale = b.writes[-1]
        before = len(b.writes)
        b.page.get_by_role("button", name="Reload and compare", exact=True).click()
        review = b.page.locator(".record-reconciliation")
        expect(review).to_contain_text("9007199254740993")
        expect(review).to_contain_text(entered["score"])
        proceed = review.get_by_role("button", name="Continue with reviewed values", exact=True)
        expect(proceed).to_be_disabled()
        assert len(b.writes) == before
        latest = other.get(path(record))
        assert latest == winner["result"]["value"]
        review.get_by_label("Keep my input for " + SCORE, exact=True).focus()
        b.page.keyboard.press("Space")
        proceed.focus()
        b.page.keyboard.press("Enter")
        expect(b.page.get_by_label(NOTES, exact=True)).to_have_value(
            "Independent first editor · Größe 測定"
        )
        submitted = pending(b, fixture, other, keyboard=True)
        outcome = settle(b, fixture, other, submitted)
        final = other.get(path(record))
        assert final == outcome["result"]["value"]
        assert final["properties"]["FORMS_NOTES"] == latest["properties"]["FORMS_NOTES"]
        assert final["properties"]["FORMS_SCORE"]["value"] == entered["score"]
        fresh = b.writes[-1]
        assert fresh["precondition"] == '"' + latest["revision"] + '"'
        assert fresh["idempotency_key"] != stale["idempotency_key"]
        b.actions.append(
            "Explicitly compare and choose the retained score; preserve the first editor's note"
        )
        b.capture("two-session-reconciliation.png")
        graphical = b.report()
        graphical["independent_first_session"] = a.report()
    fixture.leave()
    return {
        "client": graphical,
        "independent_sessions": 2,
        "first_save": {"operation_state": winner["state"]},
        "entered_inputs": entered,
        "stale_save": {
            "problem_status": failed["error"]["status"],
            "success_shown": False,
            "retained_inputs": retained,
            "idempotency_key": stale["idempotency_key"],
        },
        "reload": {
            "explicit_user_action": True,
            "mutation_requests": 0,
            "revision": fresh["precondition"],
        },
        "reconciliation": {
            "server_values_visible": True,
            "retained_values_visible": True,
            "explicit_choices_required": True,
            "automatic_overwrite": False,
        },
        "reconciled_save": {
            **fresh,
            "operation_state": outcome["state"],
            "first_session_changes_preserved": True,
            "user_choices_applied": True,
        },
        "native_readback": readback(fixture.reference, final),
    }


def retry(fixture, client, data):
    record = create(fixture, client, data)
    prior = history(fixture, record["id"])
    with browser(fixture, browser_type=CollaborationBrowser) as b:
        open_record(b, record, editing=True)
        b.page.get_by_label(SCORE, exact=True).fill("9007199254741013")
        entered = {"score": b.page.get_by_label(SCORE, exact=True).input_value()}
        b.drop_next_write = True
        b.page.get_by_role("button", name="Save record", exact=True).click()
        retry_button = b.page.get_by_role("button", name="Retry the same request", exact=True)
        expect(retry_button).to_be_visible()
        no_success(b.page)
        retained = {"score": b.page.get_by_label(SCORE, exact=True).input_value()}
        assert retained == entered
        original = b.writes[-1]
        assert original["actual_response_lost"] and original["status"] == 202
        retry_button.click()
        expect(b.page.get_by_role("button", name="Refresh save status", exact=True)).to_be_visible()
        retried = b.writes[-1]
        for field in ("idempotency_key", "precondition", "body", "operation_id"):
            assert original[field] == retried[field]
        receipt = settle(b, fixture, client, b.mutations[-1])
        current = client.get(path(record))
        assert current == receipt["result"]["value"]
        after = history(fixture, record["id"])
        assert not multiset(prior) - multiset(after)
        assert sum((multiset(after) - multiset(prior)).values()) == 1
        b.actions.append(
            "Retry the original accepted request after discarding its real response; observe one completed effect"
        )
        graphical = b.report()
    fixture.leave()
    return {
        "client": graphical,
        "entered_inputs": entered,
        "retained_inputs": retained,
        "interruption": {
            "actual_response_lost": original["actual_response_lost"],
            "success_shown": False,
        },
        "original_request": original,
        "retry": retried,
        "operation_id_before_retry": original["operation_id"],
        "operation_id_after_retry": retried["operation_id"],
        "native_effect_count": 1,
        "duplicate_history_entries": 0,
        "completion": {"operation_state": receipt["state"], "success_shown": True},
        "native_readback": readback(fixture.reference, current),
    }
