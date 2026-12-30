import copy
import hashlib
import json
import sys
from pathlib import Path

import pytest

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT / "tools"))
from native_file_access import verify as verify_access  # noqa: E402
from native_file_access import verify_attribution  # noqa: E402
from native_file_catalog import verify as verify_catalog  # noqa: E402
from native_file_cross_owner import verify as verify_cross_owner  # noqa: E402
from native_file_edges import verify as verify_edges  # noqa: E402
from native_file_edges import verify_kind_collisions  # noqa: E402
from native_file_observations import parse_listing, verify_observations  # noqa: E402
from native_file_placements import verify as verify_placements  # noqa: E402


def observations():
    manifest = json.loads(
        (ROOT / "fixtures/manifests/openbis-7.0.0-afs-lifecycle.json").read_text()
    )
    path = ROOT / manifest["observations"]["path"]
    assert hashlib.sha256(path.read_bytes()).hexdigest() == manifest["observations"]["sha256"]
    return json.loads(path.read_text())


def cross_owner_observations():
    manifest = json.loads(
        (ROOT / "fixtures/manifests/openbis-7.0.0-afs-lifecycle.json").read_text()
    )
    selected = manifest["cross_owner_observations"]
    path = ROOT / selected["path"]
    assert hashlib.sha256(path.read_bytes()).hexdigest() == selected["sha256"]
    return json.loads(path.read_text())


def test_native_cross_owner_transfers_retain_exact_history_and_catalog_effects():
    verify_cross_owner(cross_owner_observations())


@pytest.mark.parametrize(
    "stage",
    [
        "file_copied_target",
        "file_moved_target",
        "directory_copied_target",
        "directory_moved_target",
    ],
)
def test_cross_owner_verification_rejects_changed_retained_bytes(stage):
    report = cross_owner_observations()
    next(r for r in report["stages"][stage] if not r["directory"])["sha256"] = "0" * 64
    with pytest.raises(RuntimeError, match="destination bytes/history differ"):
        verify_cross_owner(report)


def test_cross_owner_verification_checks_owner_attribution():
    report = cross_owner_observations()
    report["stages"]["file_moved_target"][0]["owner"] = report["owner"]
    with pytest.raises(RuntimeError, match="wrong owner"):
        verify_cross_owner(report)


def test_cross_owner_verification_keeps_native_missing_owner_listing_error_explicit():
    report = cross_owner_observations()
    report["target_listing_before"]["status"] = 200
    with pytest.raises(RuntimeError, match="empty owner listing"):
        verify_cross_owner(report)


def test_committed_native_observations_preserve_bytes_and_version_lifecycle():
    verify_observations(observations())


def catalog_observations():
    manifest = json.loads(
        (ROOT / "fixtures/manifests/openbis-7.0.0-afs-lifecycle.json").read_text()
    )
    selected = manifest["catalog_observations"]
    path = ROOT / selected["path"]
    assert hashlib.sha256(path.read_bytes()).hexdigest() == selected["sha256"]
    return json.loads(path.read_text())


def test_native_catalog_observations_distinguish_registration_from_later_file_edits():
    verify_catalog(catalog_observations())


def edge_observations():
    manifest = json.loads(
        (ROOT / "fixtures/manifests/openbis-7.0.0-afs-lifecycle.json").read_text()
    )
    selected = manifest["edge_observations"]
    path = ROOT / selected["path"]
    assert hashlib.sha256(path.read_bytes()).hexdigest() == selected["sha256"]
    return json.loads(path.read_text())


def test_native_trash_collisions_merge_without_losing_versions_or_reusing_cached_hashes():
    report = edge_observations()
    verify_edges(report)
    verify_catalog(report)


@pytest.mark.parametrize("stage", ["collision_second", "merge_second"])
def test_collision_verification_rejects_lost_earlier_versions(stage):
    report = edge_observations()
    report["stages"][stage] = [row for row in report["stages"][stage] if "#" not in row["path"]]
    with pytest.raises(RuntimeError, match="earlier"):
        verify_edges(report)


def test_hash_verification_rejects_stale_native_cache():
    report = edge_observations()
    report["edges"]["hash_after"] = report["edges"]["hash_before"]
    with pytest.raises(RuntimeError, match="stale"):
        verify_edges(report)


def owner_observations():
    manifest = json.loads(
        (ROOT / "fixtures/manifests/openbis-7.0.0-afs-lifecycle.json").read_text()
    )
    selected = manifest["owner_observations"]
    path = ROOT / selected["path"]
    assert hashlib.sha256(path.read_bytes()).hexdigest() == selected["sha256"]
    return json.loads(path.read_text())


def test_native_owner_effects_and_fresh_session_immutable_data_restrictions():
    report = owner_observations()
    verify_access(report)
    verify_catalog(report)


def test_owner_verification_rejects_invented_updates_after_first_registration():
    report = owner_observations()
    report["owner_rows"]["replaced"][0]["pers_id_modifier"] = 99999
    with pytest.raises(RuntimeError, match="changed the owner"):
        verify_access(report)


def test_owner_verification_rejects_a_cached_grant_as_current_authorization():
    report = owner_observations()
    report["owner_access"]["immutable"]["fresh_session"]["write_status"] = 200
    with pytest.raises(RuntimeError, match="stale write grant"):
        verify_access(report)


def attributed_observations():
    manifest = json.loads(
        (ROOT / "fixtures/manifests/openbis-7.0.0-afs-lifecycle.json").read_text()
    )
    selected = manifest["attribution_observations"]
    path = ROOT / selected["path"]
    assert hashlib.sha256(path.read_bytes()).hexdigest() == selected["sha256"]
    return json.loads(path.read_text())


def test_native_first_file_registration_attributes_a_different_authorized_writer():
    report = attributed_observations()
    verify_attribution(report)
    verify_catalog(report)
    verify_access(report)


def test_attribution_verification_rejects_retaining_the_previous_owner_modifier():
    report = attributed_observations()
    case = report["initial_attribution"]
    case["after"][0]["pers_id_modifier"] = case["before"][0]["pers_id_modifier"]
    with pytest.raises(RuntimeError, match="lost writer attribution"):
        verify_attribution(report)


def placement_observations():
    manifest = json.loads(
        (ROOT / "fixtures/manifests/openbis-7.0.0-afs-lifecycle.json").read_text()
    )
    selected = manifest["placement_observations"]
    path = ROOT / selected["path"]
    assert hashlib.sha256(path.read_bytes()).hexdigest() == selected["sha256"]
    return json.loads(path.read_text())


def kind_collision_observations():
    manifest = json.loads(
        (ROOT / "fixtures/manifests/openbis-7.0.0-afs-lifecycle.json").read_text()
    )
    selected = manifest["kind_collision_observations"]
    path = ROOT / selected["path"]
    assert hashlib.sha256(path.read_bytes()).hexdigest() == selected["sha256"]
    return json.loads(path.read_text())


def test_native_mixed_kind_trash_collisions_preserve_both_entries():
    report = kind_collision_observations()
    verify_kind_collisions(report)
    verify_catalog(report, initial_stage="older_directory_before")


def test_native_mixed_kind_verification_rejects_replaced_older_directory_bytes():
    report = kind_collision_observations()
    retained = next(
        row
        for row in report["stages"]["older_directory_after"]
        if row["path"].endswith("/retained")
    )
    retained["sha256"] = hashlib.sha256(b"newer").hexdigest()
    with pytest.raises(RuntimeError, match="Older trash bytes changed"):
        verify_kind_collisions(report)


def test_native_afs_registration_preserves_collection_and_object_placement():
    verify_placements(placement_observations())


def test_native_placement_verification_rejects_missing_collection_link():
    report = placement_observations()
    report["owner_placements"]["cases"]["object"]["catalog"]["dataset"][0]["expe_id"] = None
    with pytest.raises(RuntimeError, match="collection placement"):
        verify_placements(report)


def test_native_placement_verification_rejects_invented_later_owner_history():
    report = placement_observations()
    report["owner_placements"]["cases"]["collection"]["edited"]["object"][0]["pers_id_modifier"] = (
        9999
    )
    with pytest.raises(RuntimeError, match="Later AFS edits changed owner"):
        verify_placements(report)


def test_catalog_checks_reject_invented_history_or_actor_updates():
    report = catalog_observations()
    report["catalog"]["replaced"]["dataset"][0]["pers_id_modifier"] = 99999
    with pytest.raises(ValueError, match="changed catalog history"):
        verify_catalog(report)
    report = catalog_observations()
    report["catalog"]["moved"]["relationship_history"].append({"invented": True})
    with pytest.raises(ValueError, match="changed catalog history"):
        verify_catalog(report)


@pytest.mark.parametrize("stage", ["replaced", "moved", "trashed", "restored", "directory_copied"])
def test_history_checks_reject_lost_or_changed_snapshot_bytes(stage):
    report = observations()
    row = next(
        item
        for item in report["stages"][stage]
        if not item["directory"] and ".afs.snapshots/" in item["path"]
    )
    row["sha256"] = "0" * 64
    with pytest.raises(RuntimeError):
        verify_observations(report)


def test_history_checks_reject_a_file_copy_with_invented_history():
    report = observations()
    row = copy.deepcopy(
        next(
            item
            for item in report["stages"]["copied"]
            if not item["directory"] and ".afs.snapshots/" in item["path"]
        )
    )
    row["path"] = "/.afs.snapshots/copy.bin/invented"
    report["stages"]["copied"].append(row)
    with pytest.raises(RuntimeError, match="copy"):
        verify_observations(report)


def test_native_listing_parser_preserves_unicode_empty_files_and_missing_directory_size():
    rows = parse_listing(
        "owner\t/folder ü\tfolder ü\ttrue\t\t10\nowner\t/empty\tempty\tfalse\t0\t11".encode()
    )
    assert rows[0]["path"] == "/folder ü"
    assert rows[0]["size"] is None
    assert rows[1]["size"] == 0
    assert rows[1]["directory"] is False
    assert parse_listing(b"") == []


@pytest.mark.parametrize(
    "body",
    [
        b"{}",
        b"owner\t/a\ta\tunknown\t1\t1",
        b"owner\t/a\ta\tfalse\tbad\t1",
        b"owner\ta\ta\tfalse\t1\t1",
        b"\xff",
    ],
)
def test_listing_does_not_invent_entries_from_unknown_native_encoding(body):
    with pytest.raises(ValueError):
        parse_listing(body)
