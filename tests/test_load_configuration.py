"""A load run cannot quietly reduce its profile or read loose credential files."""

import importlib
import json
from pathlib import Path

import pytest


@pytest.fixture
def config(monkeypatch):
    monkeypatch.syspath_prepend(str(Path(__file__).parents[1] / "tools"))
    return importlib.import_module("load_configuration")


def profiles():
    return json.loads(
        (Path(__file__).parents[1] / "fixtures/manifests/load-profiles.json").read_text()
    )


def baseline():
    policy = profiles()
    plan = dict(policy["profiles"]["baseline"])
    plan.update({key: value for key, value in policy.items() if key not in {"format", "profiles"}})
    return dict(
        plan,
        format="openmis.load-plan/1",
        profile="baseline",
        state="planned",
        measurement_performed=False,
        cache_state="warm",
        terminate_replica_at_measurement_second=None,
    )


@pytest.mark.parametrize(
    "field,value",
    [
        ("record_count", 10),
        ("sessions", 1),
        ("measurement_seconds", 1),
        ("warmup_seconds", 0),
        ("operations_per_second", 1),
    ],
)
def test_execution_rejects_reduced_profiles(config, field, value):
    plan = baseline()
    config.validate_plan(plan, profiles())
    plan[field] = value
    with pytest.raises(ValueError, match="profile"):
        config.validate_plan(plan, profiles())


def test_credentials_require_explicit_private_regular_files(config, tmp_path):
    path = tmp_path / "sessions.json"
    path.write_text('{"token":"private-example"}')
    path.chmod(0o644)
    with pytest.raises(ValueError, match="private"):
        config.read_json(path, private=True)
    path.chmod(0o600)
    assert config.read_json(path, private=True)["token"] == "private-example"
    link = tmp_path / "redirect.json"
    link.symlink_to(path)
    with pytest.raises(ValueError, match="regular"):
        config.read_json(link, private=True)


def test_closed_loop_baseline_can_open_the_shared_page_executor(monkeypatch):
    import asyncio
    from types import SimpleNamespace
    from unittest.mock import AsyncMock

    monkeypatch.syspath_prepend(str(Path(__file__).parents[1] / "tools"))
    module = importlib.import_module("load_clients")
    client = AsyncMock()
    client.__aenter__.return_value = client
    client.negotiate.return_value = SimpleNamespace(
        active_family="openmis",
        write_mode="enabled",
        search_index_state="ready",
        installation_id="installation",
        epoch="1",
    )
    client.get_session.return_value = SimpleNamespace(
        mode="bearer",
        id="s",
        identity=SimpleNamespace(id="user"),
        expires_at="2100-01-01T00:00:00Z",
    )
    executors = []

    def connect(_endpoint, *, page_executor, **_kwargs):
        executors.append(page_executor)
        return client

    monkeypatch.setattr(module, "AsyncClient", connect)
    monkeypatch.setattr(module.httpx, "AsyncHTTPTransport", lambda **_kwargs: None)
    bindings = {
        "apis": [{"ready": {"endpoint": "https://fixture.invalid"}}],
        "sessions": [{"token": "local", "id": "s", "identity_id": "user"}] * 2,
    }

    async def preflight():
        async with module.Clients(bindings) as clients:
            await clients.open(baseline())
            assert len(executors) == 2 and executors[0] is executors[1]

    asyncio.run(preflight())
