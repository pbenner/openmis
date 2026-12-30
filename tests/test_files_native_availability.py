"""DSS transport success must not turn its observed error page into file bytes."""

import importlib
from pathlib import Path

import pytest


def test_native_http_200_unavailable_page_is_not_successful_file_content(monkeypatch):
    monkeypatch.syspath_prepend(str(Path(__file__).parents[1] / "tools"))
    module = importlib.import_module("files_dataset_states")
    observed = (
        "<html><body><h1>Error</h1>\n"
        "Resource 'original/payload/missing_bytes ü.bin' is currently unavailable. "
        "It might be archived.\n</body></html>\n\n"
    ).encode()
    assert not module.native_download_outcome(200, observed)
    assert not module.native_download_outcome(404, b"Not found")
    assert module.native_download_outcome(200, b"physical_dss native bytes")
    with pytest.raises(AssertionError):
        module.native_download_outcome(302, b"")
