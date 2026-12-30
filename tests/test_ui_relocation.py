"""Relocation must keep host prerequisites separate from bundled application libraries."""

import sys
from copy import deepcopy
from pathlib import Path
from types import SimpleNamespace

import pytest

sys.path.insert(0, str(Path(__file__).parents[1] / "tools"))
import ui_relocation  # noqa: E402


@pytest.mark.parametrize("separate_host_probe", [True, False])
def test_relocation_retains_the_selected_host_probe(tmp_path, monkeypatch, separate_host_probe):
    checkout = tmp_path / "checkout"
    runtime = checkout / ".cache" / "distribution"
    runtime.mkdir(parents=True)
    evidence = checkout / "evidence"
    evidence.mkdir()
    destination = tmp_path / "outside checkout ü"
    destination.mkdir()
    monkeypatch.setattr(ui_relocation, "__file__", str(checkout / "tools/ui_relocation.py"))
    application_prefix = [
        "/usr/bin/bwrap",
        "--ro-bind",
        str(runtime),
        "/",
        "--setenv",
        "LD_LIBRARY_PATH",
        "{application}/usr/lib",
        "--",
    ]
    host_prefix = ["/usr/bin/bwrap", "--ro-bind", str(runtime), "/", "--"]
    native = {
        "command_prefix": application_prefix,
        "runtime_probe_prefix": application_prefix,
        "relocation_parent": str(destination),
        "relocation_runtime_roots": [str(runtime)],
    }
    if separate_host_probe:
        native["probe_prefix"] = host_prefix
    original = deepcopy(native)
    changed = ui_relocation.configure({"native": native}, SimpleNamespace(root=evidence))["native"]
    assert changed["probe_prefix"] == (host_prefix if separate_host_probe else application_prefix)
    assert changed["runtime_probe_prefix"] == application_prefix
    assert changed["command_prefix"] != application_prefix
    assert ["--tmpfs", str(checkout)] == changed["command_prefix"][
        len(application_prefix) - 1 : len(application_prefix) + 1
    ]
    assert native == original
