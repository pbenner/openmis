"""Effect qualification rejects mismatched native histories and durable receipts."""

import importlib
from pathlib import Path

import pytest


@pytest.fixture
def verification(monkeypatch, tmp_path):
    monkeypatch.syspath_prepend(str(Path(__file__).parents[1] / "tools"))
    module = importlib.import_module("load_native")
    journal = importlib.import_module("load_intents").Journal(tmp_path / "intents.sqlite")
    journal.begin(
        dict(
            key="request-1",
            session=0,
            target="record-1",
            revision="r1",
            body={},
            phase="measurement",
        )
    )
    journal.acknowledge("request-1", "receipt-1")
    journal.finish("request-1", "completed", canonical_verified=True)
    seed = {"record_count": 100000, "ids_sha256": "fixture-digest", "history_high_watermark": 10}
    native = module.Native.__new__(module.Native)
    native.population = lambda _: {key: seed[key] for key in ("record_count", "ids_sha256")}
    rows = {
        "history": [{"target": "record-1", "effects": 1}],
        "jobs": [{"id": "receipt-1", "idempotency_key": "request-1", "state": "completed"}],
        "prepared": [],
    }
    native.rows = lambda query, **_kwargs: rows[
        "history"
        if "sample_properties_history" in query
        else "jobs"
        if "openmis_control.job" in query
        else "prepared"
    ]
    try:
        yield native, journal, seed, rows
    finally:
        journal.close()


def test_control_sample_distinguishes_blocked_publication_and_pending_search(verification):
    native, *_ = verification
    observation = {"pending": 11, "publication_blocked": True, "scan_complete": True, "step": 8}

    def rows(query, *, control=False):
        if "openmis_control.job" not in query:
            return [{"value": {}}]
        assert control
        assert "search_pending" in query and "publication_barrier" in query
        assert "search_projection_state" in query
        return [{"queue": [], "search": observation}]

    native.rows = rows
    sample = native.sample()
    assert sample["queue"] == []
    assert sample["search"] == observation


@pytest.mark.parametrize(
    "fault", ["missing_effect", "duplicate_effect", "wrong_job", "missing_job", "pending_prepare"]
)
def test_independent_effect_failures_cannot_be_hidden_by_client_success(verification, fault):
    native, journal, seed, rows = verification
    inventory = {"type_code": "LOAD", "mutation_property": "LOAD_VALUE"}
    assert native.effects(inventory, journal, seed)["acknowledged_effects"] == 1
    if fault == "missing_effect":
        rows["history"] = []
    elif fault == "duplicate_effect":
        rows["history"][0]["effects"] = 2
    elif fault == "wrong_job":
        rows["jobs"][0]["id"] = "another-receipt"
    elif fault == "missing_job":
        rows["jobs"] = []
    else:
        rows["prepared"] = [{"gid": "unresolved"}]
    with pytest.raises(ValueError):
        native.effects(inventory, journal, seed)
