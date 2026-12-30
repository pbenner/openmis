"""Validate measured administration effects, existing sessions and prior SDK inputs."""

import tarfile
import zipfile
from pathlib import Path

from compatibility_scenarios import load
from native_fixture import digest

ACCESS = {
    "list_identities",
    "create_identity",
    "get_identity",
    "update_identity",
    "delete_identity",
    "list_groups",
    "create_group",
    "get_group",
    "update_group",
    "delete_group",
    "list_memberships",
    "create_membership",
    "delete_membership",
    "list_roles",
    "list_grants",
    "create_grant",
    "delete_grant",
}


def native(path, case):
    value = load(path)
    assert value["format"] == "openmis.automation-evidence/1"
    assert value["state"] == "passed" and value["case"] == case
    assert value["fixture_only"] is True and value["compatibility_certified"] is False
    assert value["reference"]["patch_id"] == "openbis-7.0.0-openmis-null-array-history-1"
    assert value["before"]["schema"] == value["after"]["schema"]
    assert set(value["before"]["schema"]) == {"openbis_prod", "messages_prod", "pathinfo_prod"}
    assert value["unresolved_participants"] == [] and value["handback"]["state"] == "legacy_active"
    assert value["tested_client"] == "rust-async" and value["native_readback"]
    return value


def administration(roundtrip, permissions):
    first = native(roundtrip, "access-native-roundtrip")
    second = native(permissions, "access-effective-permissions")
    assert first["client_builds"] == second["client_builds"]
    assert first["executable_sha256"] == second["executable_sha256"]
    assert set(first["operations"]) == ACCESS
    for name, result in first["operations"].items():
        assert result["passed"] is True and result["native"] is not None
        assert result["public"] == result["native"]
        if name.startswith(("create_", "update_", "delete_")):
            assert result["operation_state"] == "completed" and result["duplicate_effects"] == 0
            assert result["operation_id"] == result["replay_operation_id"]
            assert result["operation_actor_id"] == first["request_actor_id"]
            if result["native_actor_id"] is not None:
                assert result["native_actor_id"] == first["request_actor_id"]
            else:
                assert result["native_actor_origin"] == "not_recorded_by_native_schema"
            assert len(result["native_history"]) == (1 if name == "delete_group" else 0)
    followup = first["native_followup_edit"]
    assert followup["passed"] is True and followup["origin"] == "native-api"
    assert followup["native_before"] == followup["expected_before"]
    assert followup["native_after"] != followup["native_before"]
    assert second["distinct_existing_sessions"] is True
    for name, expected in {
        "initial_no_grants": False,
        "grant_added": True,
        "grant_removed": False,
        "membership_added": True,
        "membership_removed": False,
        "membership_restored": True,
        "identity_disabled": False,
        "identity_reenabled": True,
    }.items():
        result = second[name]
        assert result["native_effective_access"] is expected
        assert (
            result["public_effective_access"] is expected and result["stale_authorized_reads"] == 0
        )
        sessions = result["existing_sessions"]
        assert len(sessions) == 2 and len({s["api_pid"] for s in sessions}) == 2
        assert len({s["endpoint"] for s in sessions}) == 2
    denials = {
        "researcher_admin_write",
        "group_self_promotion",
        "scope_escalation",
        "disabled_identity",
        "first_login_admin",
        "stale_revision",
        "missing_precondition",
        "changed_intent_replay",
    }
    assert set(second["denied"]) == denials
    for result in second["denied"].values():
        assert result["status"] in {401, 403, 404, 409, 412, 428}
        assert result["native_before"] == result["native_after"]
        assert result["successful_history_entries_added"] == 0
    return first, second


def retained_acceptance(path, task):
    value = load(path)
    assert value["state"] == "passed" and value["task"] == task
    assert value["fixture_only"] is True and value["compatibility_certified"] is False
    for name, sha in value["evidence"].items():
        assert digest(Path(name)) == sha, name
    return value


def sdk_inputs(root, packages, builds):
    """Retained SDK results apply only to identical drivers and current package source bytes."""
    manifest = load(packages / "manifest.json")
    qualification = load(Path(builds["qualification"]))
    assert qualification["state"] == "passed" and qualification["build"] == manifest
    assert builds["packages"] == manifest["artifacts"]
    for name, sha in manifest["artifacts"].items():
        assert digest(packages / name) == sha
    for name, sha in builds["sources"].items():
        assert digest(root / name) == sha
    assert digest(Path(builds["rust_binary"])) == builds["rust_sha256"]
    assert digest(Path(builds["python_source"])) == builds["python_sha256"]
    for name, sha in manifest["contract_sha256"].items():
        assert digest(root / "specs/001-openmis-foundation/contracts" / name) == sha
    for package, directory in (
        ("openmis-client", "crates/sdk"),
        ("openmis-contracts", "crates/contracts"),
    ):
        path = next(
            packages / name
            for name in manifest["artifacts"]
            if name.startswith("rust/" + package + "-")
        )
        with tarfile.open(path) as archive:
            members = {
                m.name.split("/", 1)[1]: m
                for m in archive.getmembers()
                if "/" in m.name and m.isfile()
            }
            for source in (root / directory / "src").rglob("*"):
                if source.is_file():
                    member = members[str(source.relative_to(root / directory))]
                    assert archive.extractfile(member).read() == source.read_bytes(), str(source)
    wheel = next(packages / name for name in manifest["artifacts"] if name.endswith(".whl"))
    with zipfile.ZipFile(wheel) as archive:
        for source in (root / "python/openmis/src/openmis").rglob("*"):
            if source.is_file() and "__pycache__" not in source.parts:
                assert (
                    archive.read(str(source.relative_to(root / "python/openmis/src")))
                    == source.read_bytes()
                ), str(source)
