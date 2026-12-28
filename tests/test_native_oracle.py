import importlib.util
import json
from pathlib import Path

import pytest

script = Path(__file__).resolve().parents[1] / "tools/native_oracle.py"
spec = importlib.util.spec_from_file_location("native_oracle", script)
native_oracle = importlib.util.module_from_spec(spec)
spec.loader.exec_module(native_oracle)


def profile():
    path = Path(__file__).resolve().parents[1] / "fixtures/openbis-7.0.0/seed.json"
    return json.loads(path.read_text())


def test_seed_requires_coverage_of_every_inventoried_datatype():
    data = profile()
    native_oracle.validate_profile(data, set(data["values"]))
    with pytest.raises(ValueError, match="datatype"):
        native_oracle.validate_profile(data, set(data["values"]) | {"UNSUPPORTED_NEW_TYPE"})


def test_partial_results_cannot_complete_seed():
    with pytest.raises(ValueError, match="Missing native observation"):
        native_oracle.require_complete(profile(), {"metadata": {"passed": True}})


def test_native_request_dtos_have_distinct_identifiers_without_mutating_inputs():
    values = [
        {"@type": "as.dto.sample.id.SamplePermId", "@id": 1, "permId": "native-id"},
        {"@type": "as.dto.sample.fetchoptions.SampleFetchOptions", "@id": 1},
    ]
    encoded = native_oracle.request_identities(values)
    assert encoded[0]["@id"] != encoded[1]["@id"]
    assert encoded[0]["permId"] == "native-id"
    assert values[0]["@id"] == values[1]["@id"] == 1


def test_failed_case_cannot_complete_seed():
    data = profile()
    results = {case: {"passed": True} for case in data["required_cases"]}
    results["afs_files"] = {"passed": False}
    with pytest.raises(ValueError, match="afs_files"):
        native_oracle.require_complete(data, results)


def test_afs_binary_chunks_roundtrip_nul_and_unicode():
    encoded = native_oracle.encode_chunk("owner", "/ü/file.bin", 2, 4, b"\x00\xffab")
    assert native_oracle.decode_chunk(encoded) == {
        "owner": "owner",
        "source": "/ü/file.bin",
        "offset": 2,
        "limit": 4,
        "data": b"\x00\xffab",
    }


@pytest.mark.parametrize("data", [b"", b"\0\0\0\1", b"\0\0\0\xff"])
def test_truncated_or_unsupported_afs_response_is_rejected(data):
    with pytest.raises(ValueError):
        native_oracle.decode_chunk(data)


def test_observation_rejects_transport_and_unexpected_native_failures():
    failure = {
        "error": {
            "message": "invalid integer",
            "data": {
                "exceptionTypeName": "ch.systemsx.cisd.common.exceptions.UserFailureException"
            },
        }
    }
    assert native_oracle.observe_reply(failure, 0)["accepted"] is False
    assert native_oracle.observe_reply({"result": ["native-id"]}, 0) == {
        "accepted": True,
        "result": ["native-id"],
    }
    for reply, transport in [
        (failure, 22),
        ({}, 0),
        ({"error": {"data": {"exceptionTypeName": "java.lang.NullPointerException"}}}, 0),
    ]:
        with pytest.raises(RuntimeError):
            native_oracle.observe_reply(reply, transport)
