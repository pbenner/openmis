import json

import pytest
from support.fixtures import FixtureUnavailable, load_fixture

RELEASE_SHA256 = "7e213dfa00cff20d514acd0ce2b1c4b4a9cffe944372e598df00c6b4baedd80c"


def manifest_payload():
    return {
        "release": "7.0.0",
        "release_bundle_sha256": RELEASE_SHA256,
        "source_commit": None,
        "schema_manifest": "schema.json",
        "storage_manifest": "storage.json",
        "oracle_observations": "oracle.json",
    }


def write_manifest(directory, payload):
    directory.mkdir(parents=True, exist_ok=True)
    for field in ("schema_manifest", "storage_manifest", "oracle_observations"):
        (directory / payload[field]).write_text("{}")
    manifest = directory / "reference.json"
    manifest.write_text(json.dumps(payload))
    return manifest


def test_missing_manifest_is_an_explicit_failure(monkeypatch):
    monkeypatch.delenv("OPENMIS_FIXTURE_MANIFEST", raising=False)
    with pytest.raises(FixtureUnavailable, match="OPENMIS_FIXTURE_MANIFEST"):
        load_fixture()


def test_wrong_release_is_not_accepted(tmp_path, monkeypatch):
    manifest = tmp_path / "reference.json"
    manifest.write_text(json.dumps({"release": "7.1.0"}))
    monkeypatch.setenv("OPENMIS_FIXTURE_MANIFEST", str(manifest))
    with pytest.raises(FixtureUnavailable, match="7.0.0"):
        load_fixture()


def test_unreadable_manifest_is_not_a_skip(tmp_path, monkeypatch):
    monkeypatch.setenv("OPENMIS_FIXTURE_MANIFEST", str(tmp_path / "missing.json"))
    with pytest.raises(FixtureUnavailable, match="Cannot read"):
        load_fixture()


def test_invalid_json_is_reported(tmp_path, monkeypatch):
    manifest = tmp_path / "reference.json"
    manifest.write_text("{")
    monkeypatch.setenv("OPENMIS_FIXTURE_MANIFEST", str(manifest))
    with pytest.raises(FixtureUnavailable, match="Cannot read"):
        load_fixture()


def test_missing_evidence_is_not_a_verified_fixture(tmp_path, monkeypatch):
    manifest = tmp_path / "reference.json"
    manifest.write_text(
        json.dumps(
            {
                "release": "7.0.0",
                "release_bundle_sha256": RELEASE_SHA256,
            }
        )
    )
    monkeypatch.setenv("OPENMIS_FIXTURE_MANIFEST", str(manifest))
    with pytest.raises(FixtureUnavailable, match="schema_manifest"):
        load_fixture()


def test_loader_preserves_the_supplied_evidence_mapping(tmp_path, monkeypatch):
    payload = manifest_payload()
    manifest = write_manifest(tmp_path, payload)
    monkeypatch.setenv("OPENMIS_FIXTURE_MANIFEST", str(manifest))
    assert load_fixture() == payload


@pytest.mark.parametrize("digest", [None, "", "0" * 64])
def test_source_commit_cannot_substitute_for_release_digest(tmp_path, digest):
    payload = manifest_payload()
    payload["release_bundle_sha256"] = digest
    payload["source_commit"] = "48c5cfca9c0b251828ba08535e542beb70f5c6e0"
    manifest = write_manifest(tmp_path, payload)
    with pytest.raises(FixtureUnavailable, match="release bundle SHA-256"):
        load_fixture(manifest)


def test_explicit_manifest_resolves_evidence_without_working_directory(tmp_path, monkeypatch):
    payload = manifest_payload()
    payload.pop("source_commit")
    manifest = write_manifest(tmp_path / "reference space ü", payload)
    unrelated = tmp_path / "unrelated"
    unrelated.mkdir()
    monkeypatch.chdir(unrelated)
    monkeypatch.setenv("OPENMIS_FIXTURE_MANIFEST", str(unrelated / "absent.json"))
    assert load_fixture(manifest) == payload


@pytest.mark.parametrize("commit", [False, 42, "tag-7.0.0", "z" * 40])
def test_malformed_optional_commit_is_rejected(tmp_path, commit):
    payload = manifest_payload()
    payload["source_commit"] = commit
    with pytest.raises(FixtureUnavailable, match="source commit"):
        load_fixture(write_manifest(tmp_path, payload))


def test_relative_manifest_requires_explicit_resolution(tmp_path, monkeypatch):
    write_manifest(tmp_path, manifest_payload())
    monkeypatch.chdir(tmp_path)
    with pytest.raises(FixtureUnavailable, match="absolute"):
        load_fixture("reference.json")
