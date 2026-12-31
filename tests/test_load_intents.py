"""Durable load intent tracking never invents success after a lost response."""

import importlib
from pathlib import Path

import pytest


@pytest.fixture
def journal(monkeypatch, tmp_path):
    monkeypatch.syspath_prepend(str(Path(__file__).parents[1] / "tools"))
    module = importlib.import_module("load_intents")
    with module.Journal(tmp_path / "intents.sqlite") as value:
        yield value, module


def intent(key="one", target="record-1"):
    return dict(
        key=key,
        session=0,
        target=target,
        revision="r1",
        body={"properties": {}},
        phase="measurement",
    )


def test_intent_is_durable_before_an_acknowledgement_and_reserves_target(journal):
    value, module = journal
    value.begin(intent())
    with module.Journal(value.path, reopen=True) as recovered:
        assert recovered.get("one")["operation_id"] is None
        assert recovered.reserved("record-1")
        assert recovered.summary()["uncertain"] == 1
    with pytest.raises(ValueError, match="reserved"):
        value.begin(intent("two"))


def test_retries_cannot_change_an_acknowledged_operation_identity(journal):
    value, _ = journal
    value.begin(intent())
    value.acknowledge("one", "operation-1")
    value.acknowledge("one", "operation-1")
    with pytest.raises(ValueError, match="identity"):
        value.acknowledge("one", "operation-2")
    assert value.get("one")["operation_id"] == "operation-1"


def test_duplicate_operation_for_distinct_intents_is_rejected(journal):
    value, _ = journal
    value.begin(intent())
    value.begin(intent("two", "record-2"))
    value.acknowledge("one", "operation-1")
    with pytest.raises(ValueError, match="identity"):
        value.acknowledge("two", "operation-1")


def test_terminal_failure_is_preserved_and_success_requires_canonical_readback(journal):
    value, _ = journal
    value.begin(intent())
    value.acknowledge("one", "operation-1")
    with pytest.raises(ValueError, match="readback"):
        value.finish("one", "completed", canonical_verified=False)
    assert value.reserved("record-1")
    value.finish("one", "failed", canonical_verified=False)
    assert not value.reserved("record-1")
    assert value.summary()["failed"] == 1 and value.summary()["completed"] == 0


def test_unfinished_verification_cursor_preserves_the_original_failure(journal):
    value, module = journal
    value.begin(intent())
    value.begin(intent("two", "record-2"))
    with pytest.raises(ValueError, match="receipt mismatch"):
        with module.Journal(value.path, reopen=True) as reader:
            cursor = reader.db.execute("SELECT key FROM intent ORDER BY rowid")
            assert cursor.fetchone()["key"] == "one"
            raise ValueError("receipt mismatch")
    assert value.summary()["uncertain"] == 2
