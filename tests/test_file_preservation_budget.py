"""Large acceptance workloads require an explicit bounded hashing inventory."""

import hashlib
import importlib
from pathlib import Path

import pytest


def test_file_inventory_enforces_the_selected_budget_and_preserves_exact_bytes(
    tmp_path, monkeypatch
):
    monkeypatch.syspath_prepend(str(Path(__file__).parents[1] / "tools"))
    snapshot = importlib.import_module("compatibility_preservation").file_snapshot
    path = tmp_path / "Größe 測定.bin"
    path.write_bytes(b"\x00\xffA")
    with pytest.raises(ValueError, match="budget exceeded"):
        snapshot(tmp_path, max_total_bytes=2)
    assert snapshot(tmp_path, max_total_bytes=3) == {
        path.name: {"size": 3, "sha256": hashlib.sha256(path.read_bytes()).hexdigest()}
    }
    link = tmp_path / "redirected"
    link.symlink_to(path)
    with pytest.raises(ValueError, match="Unexpected link"):
        snapshot(tmp_path, max_total_bytes=100)
    assert path.read_bytes() == b"\x00\xffA"


def test_large_fixture_does_not_silently_remove_the_default_inventory_bound(tmp_path, monkeypatch):
    monkeypatch.syspath_prepend(str(Path(__file__).parents[1] / "tools"))
    snapshot = importlib.import_module("compatibility_preservation").file_snapshot
    with (tmp_path / "sparse").open("wb") as stream:
        stream.truncate(67_108_865)
    with pytest.raises(ValueError, match="budget exceeded"):
        snapshot(tmp_path)
    for limit in (0, -1, 1 << 41, 1.5):
        with pytest.raises(ValueError, match="bounded"):
            snapshot(tmp_path, max_total_bytes=limit)
