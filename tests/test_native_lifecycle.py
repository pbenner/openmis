import importlib
from pathlib import Path
from types import SimpleNamespace

import pytest


@pytest.fixture
def physical(monkeypatch):
    monkeypatch.syspath_prepend(str(Path(__file__).resolve().parents[1] / "tools"))
    return importlib.import_module("native_lifecycle_physical")


def reference(address):
    def rows(database, query):
        assert database == "openbis_prod"
        assert "code='DSS_CUSTOM'" in query
        return [{"remote_url": address}]

    return SimpleNamespace(rows=rows)


def test_physical_probe_uses_the_registered_datastore_port(physical):
    assert physical.datastore_base(reference("http://127.0.0.1:19081"), "DSS_CUSTOM") == (
        "http://127.0.0.1:19081/datastore_server/"
    )


@pytest.mark.parametrize(
    "address",
    [
        "",
        "file:///tmp/store",
        "http://example.org",
        "http://127.0.0.1:19081/other",
        "http://user:pass@127.0.0.1:19081",
        "http://127.0.0.1:19081?redirect=external",
        "http://127.0.0.1:19081#other",
    ],
)
def test_physical_probe_rejects_nonfixture_or_ambiguous_endpoints(physical, address):
    with pytest.raises(ValueError):
        physical.datastore_base(reference(address), "DSS_CUSTOM")
