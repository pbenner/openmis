"""Retired process markers cannot alias live PIDs in a new container namespace."""

import importlib
from pathlib import Path
from types import SimpleNamespace

import pytest


@pytest.fixture
def launcher(tmp_path, monkeypatch):
    monkeypatch.syspath_prepend(str(Path(__file__).parents[1] / "tools"))
    module = importlib.import_module("compatibility_fixture")
    home = tmp_path / "installed/servers/datastore_server"
    home.mkdir(parents=True)
    (tmp_path / "evidence").mkdir()
    pid = home / "datastore_server.pid"
    pid.write_text("73\n")
    marker = home / "SERVER_STARTED"
    marker.write_text("retired ready marker")
    commands = []
    exists = [False]

    def engine(args, **kwargs):
        commands.append(args)
        return SimpleNamespace(
            returncode=0 if exists[0] or args[0] == "run" else 1, stdout="new-container\n"
        )

    fixture = SimpleNamespace(
        root=tmp_path,
        prefix="fixture",
        mount="/selected-mount",
        config={"namespace_mode": "single-id-namespace"},
        runtime={"java": {"image": "pinned-fixture-image"}},
        runtime_roots=lambda: [home],
        engine=engine,
    )
    return module, fixture, pid, marker, commands, exists


def test_archives_stale_pid_before_launching_new_namespace(launcher):
    module, fixture, pid, marker, commands, _ = launcher
    assert module.CycleFixture.launch_java(fixture, "dss", "fixture", 2) == "new-container"
    assert not pid.exists() and not marker.exists()
    archived = list((fixture.root / "evidence").glob("retired-pid-dss-2-*.txt"))
    assert len(archived) == 1 and archived[0].read_text() == "73\n"
    assert commands[0] == ["container", "exists", "fixture-dss"]
    assert "DSS_HOME=/selected-mount/installed/servers/datastore_server" in commands[1]


@pytest.mark.parametrize("fault", ["existing-container", "redirected-pid", "invalid-pid"])
def test_launch_preserves_markers_when_retirement_is_not_proven(launcher, fault):
    module, fixture, pid, marker, commands, exists = launcher
    if fault == "existing-container":
        exists[0] = True
    elif fault == "redirected-pid":
        target = pid.with_suffix(".saved")
        pid.rename(target)
        pid.symlink_to(target)
    else:
        pid.write_text("not a PID")
    with pytest.raises(ValueError):
        module.CycleFixture.launch_java(fixture, "dss", "fixture", 2)
    assert pid.exists() and marker.exists()
    assert all(command[0] != "run" for command in commands)
