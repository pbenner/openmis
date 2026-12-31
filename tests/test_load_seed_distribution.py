"""Seed links must remain representative without creating an unbounded star."""

import importlib
from collections import Counter
from pathlib import Path


def test_full_baseline_links_use_existing_records_with_bounded_fan_in(monkeypatch):
    monkeypatch.syspath_prepend(str(Path(__file__).parents[1] / "tools"))
    seed = importlib.import_module("load_seed")
    previous, seen = [], set()
    references, parents = Counter(), Counter()
    for start in range(0, 100000, 256):
        stop = min(start + 256, 100000)
        rows = seed.creations(start, stop, previous, "space")
        assert len(rows) == stop - start
        for i, row in enumerate(rows, start):
            assert row["properties"]["FORMS_SCORE"] == str(9007199254740993 + i)
            target = row["properties"].get("FORMS_REFERENCE")
            if target:
                assert target in seen
                references[target] += 1
            for parent in row.get("parentIds", []):
                assert parent["permId"] in seen
                parents[parent["permId"]] += 1
        previous = ["record-" + str(i) for i in range(start, stop)]
        seen.update(previous)
    assert sum(references.values()) == 33248
    assert sum(parents.values()) == 9974
    assert max(references.values()) == max(parents.values()) == 1


def test_load_candidate_binds_local_sources_without_inheriting_acceptance(monkeypatch, tmp_path):
    import hashlib
    import json

    monkeypatch.syspath_prepend(str(Path(__file__).parents[1] / "tools"))
    setup = importlib.import_module("load_prepare")
    source = tmp_path / "source.json"
    previous = {"adapter_revision": "old", "acceptance": {"test": "old"}, "schema_revision": "same"}
    source.write_text(json.dumps(previous))
    candidate = json.loads(setup.candidate_profile(source, tmp_path, "load").read_text())
    inventory = json.loads((tmp_path / "adapter-files.json").read_text())
    digest = hashlib.sha256(json.dumps(inventory, sort_keys=True, separators=(",", ":")).encode())
    assert candidate["adapter_revision"] == digest.hexdigest()
    assert "openbis_7_0/mutations/research.rs" in inventory
    assert candidate["acceptance"] == {}
    assert candidate["schema_revision"] == previous["schema_revision"]
    assert json.loads(source.read_text()) == previous
