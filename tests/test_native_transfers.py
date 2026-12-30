"""Frozen native facts, with corrupted-evidence checks independent of Rust."""

import copy
import hashlib
import json
import sys
from pathlib import Path

import pytest

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT / "tools"))

from native_transfer_verify import verify  # noqa: E402


def observations():
    manifest = json.loads(
        (ROOT / "fixtures/manifests/openbis-7.0.0-physical-uploads.json").read_text()
    )
    raw = (ROOT / manifest["observations"]).read_bytes()
    assert hashlib.sha256(raw).hexdigest() == manifest["observations_sha256"]
    result = json.loads(raw)
    assert result["state"] == "complete"
    assert result["native_before"] == result["native_after"]
    return result


def test_native_physical_uploads_preserve_bytes_owners_and_index_metadata():
    verify(observations())


@pytest.mark.parametrize(
    "corruption", ["bytes", "crc", "time", "parent", "owner", "history", "message", "size"]
)
def test_native_upload_verifier_rejects_inconsistent_evidence(corruption):
    report = copy.deepcopy(observations())
    case = report["cases"]["bound_object"]
    catalog = case["catalog"]
    file = next(row for row in catalog["pathinfo_files"] if not row["is_directory"])
    if corruption == "bytes":
        case["downloads"]["root.bin"]["sha256"] = "0" * 64
    elif corruption == "crc":
        file["checksum_crc32"] = 1
    elif corruption == "time":
        file["last_modified"] = "2020-01-01T00:00:00+00:00"
    elif corruption == "parent":
        file["parent_id"] = None
    elif corruption == "owner":
        catalog["dataset"][0]["expe_id"] = None
    elif corruption == "history":
        catalog["relationship_history"][0]["entity_kind"] = "EXPERIMENT"
    elif corruption == "message":
        catalog["messages"][0]["meta_data"] = {}
    else:
        catalog["physical"][0]["size"] = None
    with pytest.raises(RuntimeError):
        verify(report)
