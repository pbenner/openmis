"""Fencing sentinels must not hide real changes in the configured native store."""

import copy
import importlib
from pathlib import Path
from types import SimpleNamespace

import pytest


@pytest.mark.parametrize("native_changed", [False, True])
def test_native_preservation_excludes_external_probes_but_checks_native_paths(
    tmp_path, monkeypatch, native_changed
):
    monkeypatch.syspath_prepend(str(Path(__file__).parents[1] / "tools"))
    module = importlib.import_module("files_lifecycle_observations")
    original = {
        "research_content": {
            "openbis_prod": {"data_all": {"sha256": "a"}, "external_data": {"sha256": "b"}}
        },
        "history": {"openbis_prod": {"data_history": {"sha256": "c"}}},
        "files": {"relocated-store/cycle-fence-1/research.bin": {"sha256": "retained"}},
    }
    after = copy.deepcopy(original)
    after["files"]["cycle-fence-1/held-file"] = {"sha256": "operator-probe"}
    after["files"]["private-staging/assembled"] = {"sha256": "staging"}
    if native_changed:
        after["files"]["relocated-store/cycle-fence-1/research.bin"] = {"sha256": "changed"}
    fixture = SimpleNamespace(
        root=tmp_path,
        reference=SimpleNamespace(root=tmp_path / "native"),
        storage_settings={"committed_root": str(tmp_path / "native/content/relocated-store")},
        preserve=lambda: after,
        rows=lambda _query: [],
    )
    if native_changed:
        with pytest.raises(AssertionError):
            module.preserved(fixture, original, set())
    else:
        observed = module.preserved(fixture, original, set())
        assert observed["before"]["unrelated_files"] == original["files"]
        assert observed["after"]["unrelated_files"] == original["files"]
    assert (tmp_path / "file-preservation-before.json").exists()
    assert (tmp_path / "file-preservation-after.json").exists()


def test_owned_file_exclusion_uses_catalog_location_not_matching_path_components(
    tmp_path, monkeypatch
):
    monkeypatch.syspath_prepend(str(Path(__file__).parents[1] / "tools"))
    module = importlib.import_module("files_lifecycle_observations")
    original = {
        "research_content": {"openbis_prod": {"data_all": {}, "external_data": {}}},
        "history": {},
        "files": {
            "store/share/catalog-location/file": {"sha256": "original-owned"},
            "store/share/unrelated/owner/file": {"sha256": "original-unrelated"},
        },
    }
    after = copy.deepcopy(original)
    after["files"]["store/share/catalog-location/file"] = {"sha256": "edited-owned"}
    fixture = SimpleNamespace(
        root=tmp_path,
        reference=SimpleNamespace(
            root=tmp_path / "native",
            rows=lambda *_args: [
                {"code": "owner", "store": "AFS", "share_id": "1", "location": "catalog-location"}
            ],
        ),
        storage_settings={
            "committed_root": str(tmp_path / "native/content/store"),
            "stores": [{"code": "AFS", "share": "1", "relative_prefix": "share"}],
        },
        preserve=lambda: after,
        rows=lambda _query: [],
    )
    observed = module.preserved(fixture, original, {"owner"})
    assert set(observed["before"]["unrelated_files"]) == {"store/share/unrelated/owner/file"}
    after["files"]["store/share/unrelated/owner/file"] = {"sha256": "unexpected-change"}
    with pytest.raises(AssertionError):
        module.preserved(fixture, original, {"owner"})
