"""A release string must not admit an unpatched or stale native worker."""

import importlib
import json
import os
from copy import deepcopy
from hashlib import sha256
from pathlib import Path
from types import SimpleNamespace

import pytest


@pytest.fixture
def reference(tmp_path, monkeypatch):
    monkeypatch.syspath_prepend(str(Path(__file__).parents[1] / "tools"))
    module = importlib.import_module("compatibility_reference")
    paths = {
        "as": "servers/openBIS-server/jetty/webapps/openbis/WEB-INF/lib/server-application-server-7.0.0+1782999440.jar",
        "dss_as": "servers/datastore_server/lib/server-application-server-7.0.0+1782999440.jar",
        "dss": "servers/datastore_server/lib/server-original-data-store-7.0.0+1782999440.jar",
        "afs": "servers/afs-server/lib/server-data-store.jar",
    }
    hashes = {}
    for label, relative in paths.items():
        path = tmp_path / "installed" / relative
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_bytes(b"patched" if label in ("as", "dss_as") else label.encode())
        os.utime(path, (1, 1))
        hashes[label] = sha256(path.read_bytes()).hexdigest()
    patch_id = "openbis-7.0.0-openmis-null-array-history-1"
    patch = {
        "format": "openmis.local-openbis-patch/1",
        "patch_id": patch_id,
        "upstream_release": "7.0.0",
        "release_bundle_sha256": "a" * 64,
        "upstream_server_sha256": "b" * 64,
        "patched_server_sha256": hashes["as"],
    }
    profile = {
        "id": patch_id + "-candidate",
        "release": "7.0.0",
        "artifacts": {"bundle_sha256": "a" * 64, "server_sha256": hashes["as"]},
        "required_services": {k: hashes[k] for k in ("as", "dss", "afs")},
    }
    state = {"Running": True, "StartedAt": "2026-01-01T00:00:00.000000000Z"}

    def engine(args):
        return SimpleNamespace(
            stdout=json.dumps({"Id": "c" * 64, "Image": "sha256:" + "d" * 64, "State": state})
        )

    def execute(family, args):
        assert family in ("as", "dss", "afs") and args[0] == "sha256sum"
        path = tmp_path / Path(args[1]).relative_to("/native")
        return SimpleNamespace(stdout=sha256(path.read_bytes()).hexdigest() + "  " + args[1])

    fixture = SimpleNamespace(
        root=tmp_path,
        mount="/native",
        prefix="test",
        engine=engine,
        execute=execute,
        runtime={
            "release_bundle_sha256": "a" * 64,
            "server_jar": {"sha256": "b" * 64},
            "java": {"image_id": "d" * 64},
        },
    )
    return module, fixture, profile, patch, paths, state


def test_reference_records_both_loaded_server_copies(reference):
    module, fixture, profile, patch, _, _ = reference
    result = module.verify_installed_reference(fixture, profile, patch)
    assert result["patch_id"] == patch["patch_id"]
    assert result["server_sha256"] == patch["patched_server_sha256"]
    assert set(result["libraries"]) == {"as", "dss_as", "dss", "afs"}
    assert result["libraries"]["as"]["worker_id"] == "c" * 64
    assert result["compatibility_certified"] is False


@pytest.mark.parametrize("label", ["as", "dss_as", "dss", "afs"])
@pytest.mark.parametrize("fault", ["missing", "wrong", "symlink"])
def test_reference_rejects_missing_wrong_and_redirected_libraries(reference, label, fault):
    module, fixture, profile, patch, paths, _ = reference
    path = fixture.root / "installed" / paths[label]
    if fault == "wrong":
        path.write_bytes(b"upstream")
    else:
        saved = path.with_suffix(".saved")
        path.rename(saved)
        if fault == "symlink":
            path.symlink_to(saved)
    with pytest.raises(ValueError, match="library"):
        module.verify_installed_reference(fixture, profile, patch)


@pytest.mark.parametrize("fault", ["stopped", "old-worker", "profile", "patch", "upstream"])
def test_reference_rejects_stale_workers_and_mismatched_selection(reference, fault):
    module, fixture, profile, patch, _, state = reference
    if fault == "stopped":
        state["Running"] = False
    elif fault == "old-worker":
        state["StartedAt"] = "1970-01-01T00:00:00Z"
    elif fault == "profile":
        profile = deepcopy(profile)
        profile["artifacts"]["server_sha256"] = "b" * 64
    elif fault == "patch":
        patch = None
    else:
        patch["upstream_server_sha256"] = "e" * 64
    with pytest.raises(ValueError):
        module.verify_installed_reference(fixture, profile, patch)


@pytest.mark.parametrize("enabled", [True, False])
def test_authorization_policy_is_derived_from_native_configuration(reference, enabled):
    module, fixture, _, _, _, _ = reference
    path = fixture.root / "installed/servers/openBIS-server/jetty/etc/service.properties"
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(
        "authorization-component-factory=active-authorization\n"
        f"authorization.project-level.enabled={str(enabled).lower()}\n"
        "authorization.project-level.users=.*\n"
    )
    assert module.authorization_policy(fixture)["project_level_authorization"] is enabled


@pytest.mark.parametrize(
    "setting",
    [
        "authorization.project-level.enabled=maybe",
        "authorization.project-level.users=fixture_admin",
        "authorization-component-factory=no-authorization",
    ],
)
def test_unqualified_authorization_settings_cannot_silently_grant_project_access(
    reference, setting
):
    module, fixture, _, _, _, _ = reference
    path = fixture.root / "installed/servers/openBIS-server/jetty/etc/service.properties"
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(
        "authorization-component-factory=active-authorization\n"
        "authorization.project-level.enabled=true\n"
        "authorization.project-level.users=.*\n" + setting + "\n"
    )
    with pytest.raises(ValueError, match="authorization"):
        module.authorization_policy(fixture)
