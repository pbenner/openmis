import hashlib
import importlib.util
import json
from pathlib import Path

import pytest

script = Path(__file__).resolve().parents[1] / "tools/native_fixture.py"
spec = importlib.util.spec_from_file_location("native_fixture", script)
native_fixture = importlib.util.module_from_spec(spec)
spec.loader.exec_module(native_fixture)


def config_file(directory, **changes):
    directory.mkdir(parents=True, exist_ok=True)
    data = {
        "release_archive": "inputs/release.tar.gz",
        "source_manifest": "inputs/source.json",
        "runtime_manifest": "inputs/runtime.json",
        "pack_inventory": "inputs/packs.json",
        "pack_root": "inputs/blobs",
        "output_root": "output ü",
        "manifest_path": "reports/native.json",
        "container_command": ["podman"],
        "container_env": {},
        "container_name": "openmis-unit",
        "native_mount": "/reference",
        "namespace_mode": "standard",
        "unzip": "/usr/bin/unzip",
        "zipinfo": "/usr/bin/zipinfo",
    }
    data.update(changes)
    path = directory / "fixture.json"
    path.write_text(json.dumps(data))
    return path


def test_config_paths_follow_config_file_after_relocation(tmp_path, monkeypatch):
    path = config_file(tmp_path / "config space ü")
    monkeypatch.chdir(tmp_path)
    config = native_fixture.load_config(path)
    assert config["output_root"] == path.parent / "output ü"
    assert config["release_archive"] == path.parent / "inputs/release.tar.gz"


@pytest.mark.parametrize(
    "changes",
    [
        {"unexpected": True},
        {"native_mount": "relative"},
        {"container_name": "unsafe; command"},
        {"namespace_mode": "host"},
        {"output_root": "inputs"},
        {"container_command": []},
    ],
)
def test_invalid_config_fails_before_output(tmp_path, changes):
    path = config_file(tmp_path, **changes)
    with pytest.raises(ValueError):
        native_fixture.load_config(path)
    assert not (tmp_path / "output ü").exists()


@pytest.mark.parametrize("name", ["../escape", "/escape", "a/../../escape", "a\\escape"])
def test_pack_paths_cannot_escape_roots(name):
    with pytest.raises(ValueError, match="Unsafe"):
        native_fixture.safe_relative(name)


def test_existing_installation_is_preserved(tmp_path):
    root = tmp_path / "existing"
    root.mkdir()
    marker = root / "user-file"
    marker.write_text("keep")
    with pytest.raises(ValueError, match="exists"):
        native_fixture.create_output(root)
    assert marker.read_text() == "keep"


def test_blob_digest_is_checked_before_copy(tmp_path):
    blob = tmp_path / "payload.bin"
    blob.write_bytes(b"corrupt")
    with pytest.raises(ValueError, match="checksum"):
        native_fixture.verify_file(blob, hashlib.sha256(b"original").hexdigest())


def test_only_configured_secrets_are_redacted():
    assert (
        native_fixture.redact("failure abc-SECRET safe", ["abc-SECRET"])
        == "failure [REDACTED] safe"
    )


def test_native_service_sessions_are_redacted_without_knowing_the_token():
    text = "Session token: 'etlserver-261228000916646xA88F66D7AE23435B102E8851E75C6CBC'."
    assert native_fixture.redact(text, []) == "Session token: '[REDACTED_SESSION]'."


def test_catalog_redaction_preserves_structure_but_removes_credentials():
    value = {
        "data_stores": [{"code": "DSS1", "session_token": "opaque-value", "uuid": "identity"}],
        "configuration": "password=private-value",
        "count": 2,
    }
    actual = native_fixture.redact_evidence(value, ["private-value"])
    assert actual["data_stores"][0] == {
        "code": "DSS1",
        "session_token": "[REDACTED]",
        "uuid": "identity",
    }
    assert actual["configuration"] == "password=[REDACTED]"
    assert actual["count"] == 2


def test_inspection_retains_baseline_after_seed_changes(tmp_path):
    evidence = tmp_path / "evidence"
    evidence.mkdir()
    manifest = {
        field: "evidence/oracle.json"
        for field in ("schema_manifest", "storage_manifest", "oracle_observations")
    }
    (evidence / "oracle.json").write_text('{"records": 0}')
    first, snapshot, _ = native_fixture.retain_observation(tmp_path, manifest)
    (evidence / "oracle.json").write_text('{"records": 5}')
    second, _, _ = native_fixture.retain_observation(tmp_path, manifest)
    assert first["oracle_observations"] != second["oracle_observations"]
    assert (snapshot / "oracle.json").read_text() == '{"records": 0}'
    assert (
        native_fixture.digest(snapshot / "oracle.json") == first["evidence_sha256"]["oracle.json"]
    )
