"""A slow fixture dispatch must not starve Playwright's initial receipt delivery."""

import importlib
from pathlib import Path
from types import SimpleNamespace


def test_native_dispatch_waits_for_the_page_to_receive_the_exact_operation(monkeypatch):
    monkeypatch.syspath_prepend(str(Path(__file__).parents[1] / "tools"))
    module = importlib.import_module("ui_actions")
    events = []
    receipt = {"id": "recorded-operation", "state": "completed"}

    def evaluate(_script, arguments):
        assert arguments == [receipt["id"]]
        events.append("receipt_delivered")
        return True

    def dispatch(identity):
        assert identity == receipt["id"]
        assert events == ["receipt_delivered"], "Synchronous dispatch starved receipt delivery"
        events.append("dispatched")
        return {"dispatch_status": "completed"}

    def get(path):
        assert path == "/operations/recorded-operation"
        assert events[-1] == "dispatched"
        return receipt

    page = SimpleNamespace(
        wait=lambda predicate, _message: predicate(),
        evaluate=evaluate,
        find=lambda selector: selector == {"text": "Record saved."},
    )
    result = module.settle(
        page, SimpleNamespace(dispatch=dispatch), SimpleNamespace(get=get), receipt
    )
    assert result == receipt and events == ["receipt_delivered", "dispatched"]


def test_operation_listing_cannot_starve_the_initial_reply(monkeypatch):
    monkeypatch.syspath_prepend(str(Path(__file__).parents[1] / "tools"))
    module = importlib.import_module("ui_actions")
    events = []
    receipt = {"id": "new-operation", "state": "queued"}

    def get(path):
        assert path == "/operations?limit=100"
        if not events:
            events.append("baseline")
            return {"items": [{"id": "old-operation"}]}
        assert events == ["baseline", "clicked", "delivered"], (
            "The synchronous oracle read starved the browser response callback"
        )
        events.append("readback")
        return {"items": [receipt]}

    def evaluate(_script, arguments):
        assert arguments == [["old-operation"]]
        events.append("delivered")
        return True

    page = SimpleNamespace(
        click=lambda _selector: events.append("clicked"),
        wait=lambda predicate, _message: predicate(),
        evaluate=evaluate,
        find=lambda _selector: None,
    )
    assert module.pending(page, SimpleNamespace(get=get)) == receipt
    assert events == ["baseline", "clicked", "delivered", "readback"]
