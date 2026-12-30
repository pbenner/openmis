"""Controlled orchestration regressions, not measured native acceptance."""

import importlib
import json
from pathlib import Path
from types import SimpleNamespace

import pytest


@pytest.fixture
def evidence(monkeypatch):
    monkeypatch.syspath_prepend(str(Path(__file__).parents[1] / "tools"))
    return importlib.import_module("load_run_evidence")


def test_native_readback_is_bounded_and_checks_the_latest_completed_value(
    evidence, tmp_path, monkeypatch
):
    journal_path = tmp_path / "intents.sqlite"
    with evidence.Journal(journal_path) as journal:
        for i in range(260):
            journal.db.execute(
                "INSERT INTO intent(key,session,target,revision,body,phase,state,began_ns) VALUES(?,0,?,'v',?,'measurement','completed',0)",
                (str(i), str(i % 259), json.dumps({"properties": {"VALUE": {"value": str(i)}}})),
            )
        journal.db.commit()
    calls = []

    def read(_reference, ids):
        calls.append(ids)
        assert len(ids) <= 128
        return {key: {"properties": {"VALUE": "259" if key == "0" else key}} for key in ids}

    monkeypatch.setattr(evidence, "read", read)
    result = evidence.verify_java(None, journal_path, "VALUE", tmp_path / "java.jsonl")
    assert result["records_verified"] == 259 and len(calls) == 3
    assert sum(len(c) for c in calls) == 259


def test_missing_or_different_native_values_cannot_pass(evidence, tmp_path, monkeypatch):
    path = tmp_path / "intents.sqlite"
    with evidence.Journal(path):
        pass
    with pytest.raises(ValueError, match="No completed"):
        evidence.verify_java(None, path, "VALUE", tmp_path / "empty.jsonl")
    with evidence.Journal(path, reopen=True) as journal:
        journal.db.execute(
            "INSERT INTO intent(key,session,target,revision,body,phase,state,began_ns) VALUES('key',0,'record','v',?,'measurement','completed',0)",
            (json.dumps({"properties": {"VALUE": {"value": "wanted"}}}),),
        )
        journal.db.commit()
    monkeypatch.setattr(evidence, "read", lambda *_: {"record": {"properties": {"VALUE": "wrong"}}})
    with pytest.raises(ValueError, match="Java readback"):
        evidence.verify_java(None, path, "VALUE", tmp_path / "wrong.jsonl")


def test_search_preparation_retains_waits_and_rejects_generation_changes(evidence, monkeypatch):
    values = iter(
        [
            {
                "active_family": "openmis",
                "write_mode": "enabled",
                "installation_id": "one",
                "epoch": "2",
                "search_index_state": state,
            }
            for state in ["rebuilding", "ready"]
        ]
    )
    sleeps = []
    monkeypatch.setattr(evidence.time, "sleep", sleeps.append)
    client = SimpleNamespace(get=lambda _: next(values))
    result = evidence.wait_for_search(client, timeout_seconds=30)
    assert result["observations"] == 2 and sleeps == [1]
    client.get = lambda _: {"active_family": "legacy", "write_mode": "enabled"}
    with pytest.raises(ValueError, match="generation"):
        evidence.wait_for_search(client, timeout_seconds=30)


def test_full_profile_holds_the_shared_fixture_lock(evidence, monkeypatch, tmp_path):
    runner = importlib.import_module("load_run")
    settings = tmp_path / "settings.json"
    settings.write_text(json.dumps({"evidence_root": str(tmp_path / "evidence")}))
    settings.chmod(0o600)
    args = SimpleNamespace(settings=settings)

    def owned(current):
        with pytest.raises(BlockingIOError):
            runner.run(current)
        return True

    monkeypatch.setattr(runner, "run_owned", owned)
    assert runner.run(args)


def test_final_report_hashes_the_finished_progress_file(evidence, tmp_path):
    (tmp_path / "progress.json").write_text('{"state":"running"}')
    (tmp_path / "measurement.json").write_text('{"state":"failed","offered":100}')
    report = {"state": "failed", "integrity_state": "passed"}
    evidence.finish_report(tmp_path, report)
    saved = json.loads((tmp_path / "run.json").read_text())
    assert saved["state"] == "failed" and saved["integrity_state"] == "passed"
    assert json.loads((tmp_path / "progress.json").read_text()) == {
        "state": "failed",
        "phase": "finished",
    }
    assert "run.json" not in saved["evidence"]
    assert all(
        evidence.digest(tmp_path / name) == checksum for name, checksum in saved["evidence"].items()
    )


def test_schema_comparison_uses_catalogs_without_scanning_research_tables(evidence, monkeypatch):
    queries = {"columns": "catalog columns", "sequences": "catalog sequences"}
    catalog = {
        "columns": [{"table_name": "samples_all", "column_name": "id", "data_type": "integer"}],
        "sequences": [{"sequencename": "sample_id_seq", "last_value": 100001}],
    }
    calls = []
    reference = SimpleNamespace(mount="/owned-native")

    def read(current, database, selected, *, role, socket):
        assert current is reference and selected is queries
        assert role == "fixture_reader" and socket == "/owned-native/socket"
        calls.append(database)
        return {"catalog": catalog}

    monkeypatch.setattr(evidence, "read_database", read, raising=False)
    before = evidence.schema_snapshot(reference, queries)
    assert calls == ["openbis_prod", "messages_prod", "pathinfo_prod"]
    catalog["sequences"][0]["last_value"] = 1000001
    assert evidence.schema_snapshot(reference, queries) == before
    catalog["columns"][0]["data_type"] = "bigint"
    assert evidence.schema_snapshot(reference, queries) != before
