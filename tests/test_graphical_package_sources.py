"""Only the observed empty-feature Tauri rewrite may differ from workspace bytes."""

import hashlib
import importlib
from pathlib import Path

import pytest


@pytest.mark.parametrize("change", ["identical", "empty_features", "dependency"])
def test_tauri_source_receipt_retains_dependency_and_feature_integrity(
    monkeypatch, tmp_path, change
):
    monkeypatch.syspath_prepend(str(Path(__file__).parents[1] / "tools"))
    module = importlib.import_module("us7_graphical_evidence")
    source = b'tauri-build = { version = "=2.8.1", default-features = false }\n'
    path = tmp_path / "crates/desktop/Cargo.toml"
    path.parent.mkdir(parents=True)
    path.write_bytes(source)
    built = (
        source if change == "identical" else source.replace(b"false }", b"false , features = [] }")
    )
    if change == "dependency":
        built = built.replace(b"2.8.1", b"2.9.0")
        with pytest.raises(AssertionError):
            module.source_input(
                tmp_path, "crates/desktop/Cargo.toml", hashlib.sha256(built).hexdigest()
            )
    else:
        value = module.source_input(
            tmp_path, "crates/desktop/Cargo.toml", hashlib.sha256(built).hexdigest()
        )
        assert (value is None) is (change == "identical")
